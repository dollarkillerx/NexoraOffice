//! UI tests of what the fifth batch of Writer work wired into the window:
//! text boxes as selectable objects (insert, Esc, the layout and wrap-side
//! items, Shift on a corner drag), the crop dialog, replies and resolved
//! threads in the comments panel and the Review menu, comments in notes and
//! text boxes, and tracked formatting and row changes walked from the menu.

use super::*;
use aster_surface::doc_view::{Corner, Handle, PictureLayout};
use aster_writer::{StoryId, WrapText};
use i_slint_backend_testing::ElementHandle;
use slint::Model;

fn revision(app: &App) -> u64 {
    with_doc(app, |tab| tab.view.revision())
}

fn box_text(app: &App, story: StoryId) -> Vec<String> {
    with_doc(app, |tab| {
        tab.view
            .document()
            .paragraphs_in(story)
            .iter()
            .map(|(_, p)| p.text())
            .collect()
    })
}

/// A Word document with "ab" typed and a text box inserted from the Format
/// menu, the caret in it; returns the box's story.
fn with_box(app: &App) -> StoryId {
    new_writer(app);
    type_text(&app.ui, "ab");
    app.ui.invoke_format(17);
    with_doc(app, |tab| tab.view.in_text_box()).expect("the caret is in the new box")
}

/// Put a picture of one pixel in the line after "ab" and select it.
fn with_picture(app: &App) {
    new_writer(app);
    let ui = &app.ui;
    type_text(ui, "ab");
    let id = app.shell.borrow().tabs.active_id().unwrap();
    let size = aster_shell::writer_tab::read_picture(&DOT_PNG).unwrap();
    {
        let mut shell = app.shell.borrow_mut();
        writer_ui::place_picture(
            ui,
            &mut shell,
            id,
            std::path::Path::new("dot.png"),
            Ok((DOT_PNG.to_vec(), size)),
        );
    }
    with_doc(app, |tab| {
        let start = tab.view.document().start().unwrap();
        let mut a = start.clone();
        let mut b = start;
        a.offset = 2;
        b.offset = 2 + aster_writer::OBJECT.len();
        tab.view.set_selection(a, b);
    });
    writer_ui::after_move(ui, &mut app.shell.borrow_mut());
}

#[test]
fn a_text_box_is_inserted_from_the_format_menu_and_refused_where_it_cannot_be() {
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    type_text(ui, "ab");
    assert!(ui.get_doc_can_text_box());
    ui.invoke_format(17);
    let story = with_doc(&app, |tab| tab.view.in_text_box()).expect("the caret is in the box");
    let strings = app.shell.borrow().language.strings();
    // Named in the status bar, and not insertable inside a box.
    assert_eq!(ui.get_doc_story(), 3);
    assert_eq!(status_note(ui), strings.story_textbox);
    assert!(!ui.get_doc_can_text_box());
    let before = revision(&app);
    ui.invoke_format(17);
    assert_eq!(revision(&app), before);
    // Typing goes into the box.
    type_text(ui, "Hi");
    assert_eq!(box_text(&app, story), ["Hi"]);
    // One step of undo for the box; its text is its own steps.
    ui.invoke_edit_undo();
    ui.invoke_edit_undo();
    assert!(with_doc(&app, |tab| tab
        .view
        .document()
        .text_box_sites()
        .is_empty()));
    assert!(ui.get_doc_can_text_box());
    // Not in a header either.
    ui.invoke_format(40);
    assert!(!ui.get_doc_can_text_box());
    let before = revision(&app);
    ui.invoke_format(17);
    assert_eq!(revision(&app), before);
}

#[test]
fn esc_in_a_text_box_selects_the_box_then_clears_and_typing_goes_back_in() {
    let app = app();
    let ui = &app.ui;
    let story = with_box(&app);
    let strings = app.shell.borrow().language.strings();
    type_text(ui, "Hi");
    // First Esc: the box is the selected object, the caret is out of it.
    key(ui, Key::Escape);
    with_doc(&app, |tab| {
        assert_eq!(tab.view.in_text_box(), None);
        assert_eq!(tab.view.selected_text_box(), Some(story));
    });
    assert_eq!(ui.get_doc_story(), 0);
    assert_eq!(status_note(ui), strings.story_textbox);
    // Typing goes back into the box's text.
    type_text(ui, "!");
    assert_eq!(box_text(&app, story), ["Hi!"]);
    assert_eq!(with_doc(&app, |tab| tab.view.in_text_box()), Some(story));
    // Esc again selects it again; Enter goes into the text too.
    key(ui, Key::Escape);
    assert_eq!(
        with_doc(&app, |tab| tab.view.selected_text_box()),
        Some(story)
    );
    key(ui, Key::Return);
    with_doc(&app, |tab| assert_eq!(tab.view.in_text_box(), Some(story)));
    // Enter only went in: no new line was made.
    assert_eq!(box_text(&app, story), ["Hi!"]);
    // Esc, Esc: the box is selected and then the selection is cleared, the
    // caret stays in the body, the status bar says nothing any more.
    key(ui, Key::Escape);
    key(ui, Key::Escape);
    with_doc(&app, |tab| {
        assert_eq!(tab.view.selected_text_box(), None);
        assert_eq!(tab.view.in_text_box(), None);
        assert!(!tab.view.has_selection());
    });
    assert_eq!(status_note(ui), "");
    assert_eq!(ui.get_doc_wrap(), -1);
}

#[test]
fn a_selected_text_box_takes_the_layout_and_wrap_side_items() {
    let app = app();
    let ui = &app.ui;
    let story = with_box(&app);
    // Nothing is selected as an object while the caret is in the box.
    assert_eq!(ui.get_doc_wrap(), -1);
    assert_eq!(ui.get_doc_wrap_side(), -1);
    key(ui, Key::Escape);
    // A new box is square with the text on both sides.
    assert_eq!(ui.get_doc_wrap(), 1);
    assert!(ui.get_mark_wrap_1() && !ui.get_mark_wrap_0());
    assert_eq!(ui.get_doc_wrap_side(), 0);
    assert!(ui.get_mark_side_0() && !ui.get_mark_side_1());
    assert!(!ui.get_doc_picture(), "a box is not cropped");
    ui.invoke_format(18);
    assert!(!ui.get_crop_open());
    // The sides, in the menu's order.
    for (code, side) in [
        (57, WrapText::Left),
        (58, WrapText::Right),
        (59, WrapText::Largest),
        (56, WrapText::BothSides),
    ] {
        ui.invoke_format(code);
        ui.invoke_menu_marks();
        assert_eq!(with_doc(&app, |tab| tab.view.wrap_side()), Some(side));
        let index = code - 56;
        assert_eq!(ui.get_doc_wrap_side(), index);
        assert_eq!(ui.get_mark_side_0(), index == 0);
        assert_eq!(ui.get_mark_side_1(), index == 1);
        assert_eq!(ui.get_mark_side_2(), index == 2);
        assert_eq!(ui.get_mark_side_3(), index == 3);
    }
    // Choosing the side that is in effect changes nothing.
    let before = revision(&app);
    ui.invoke_format(56);
    assert_eq!(revision(&app), before);
    // The layouts of a picture: each is marked, undo walks back.
    let layouts = [
        PictureLayout::Inline,
        PictureLayout::Square,
        PictureLayout::Tight,
        PictureLayout::TopAndBottom,
        PictureLayout::BehindText,
        PictureLayout::InFrontOfText,
    ];
    for (index, layout) in layouts.into_iter().enumerate() {
        ui.invoke_format(50 + index as i32);
        assert_eq!(
            with_doc(&app, |tab| tab.view.picture_layout()),
            Some(layout)
        );
        assert_eq!(ui.get_doc_wrap(), index as i32);
        ui.invoke_menu_marks();
        assert!(
            [
                ui.get_mark_wrap_0(),
                ui.get_mark_wrap_1(),
                ui.get_mark_wrap_2(),
                ui.get_mark_wrap_3(),
                ui.get_mark_wrap_4(),
                ui.get_mark_wrap_5()
            ]
            .iter()
            .enumerate()
            .all(|(i, on)| *on == (i == index))
        );
        // The sides apply to square and tight wrap only.
        let wrapped = matches!(layout, PictureLayout::Square | PictureLayout::Tight);
        assert_eq!(ui.get_doc_wrap_side() >= 0, wrapped, "{layout:?}");
    }
    // A side asked for where none applies changes nothing.
    let before = revision(&app);
    ui.invoke_format(57);
    assert_eq!(revision(&app), before);
    // The box is still the selected one and keeps its text.
    assert_eq!(box_text(&app, story), [""]);
    with_doc(&app, |tab| {
        assert_eq!(tab.view.selected_text_box(), Some(story))
    });
}

#[test]
fn a_picture_is_cropped_in_a_dialog_that_names_the_bad_field_or_pair() {
    let app = app();
    let ui = &app.ui;
    with_picture(&app);
    let strings = app.shell.borrow().language.strings();
    assert!(ui.get_doc_picture());
    // Inline: the sides do not apply.
    assert_eq!(ui.get_doc_wrap_side(), -1);
    ui.invoke_format(18);
    assert!(ui.get_crop_open());
    for field in [
        ui.get_crop_left(),
        ui.get_crop_top(),
        ui.get_crop_right(),
        ui.get_crop_bottom(),
    ] {
        assert_eq!(field.as_str(), "0");
    }
    // A bad number names its field and leaves the dialog open.
    let before = revision(&app);
    ui.set_crop_top("x".into());
    ui.invoke_crop_accept();
    assert!(ui.get_crop_open());
    assert_eq!(
        ui.get_crop_problem().as_str(),
        i18n::fill(strings.crop_err_number, "field", strings.crop_top)
    );
    ui.set_crop_top("0".into());
    ui.set_crop_bottom("96".into());
    ui.invoke_crop_accept();
    assert_eq!(
        ui.get_crop_problem().as_str(),
        i18n::fill(strings.crop_err_range, "field", strings.crop_bottom)
    );
    // A pair that cuts off too much names the pair.
    ui.set_crop_bottom("0".into());
    ui.set_crop_left("60".into());
    ui.set_crop_right("40".into());
    ui.invoke_crop_accept();
    assert!(ui.get_crop_open());
    assert_eq!(
        ui.get_crop_problem().as_str(),
        i18n::fill(
            &i18n::fill(strings.crop_err_pair, "first", strings.crop_left),
            "second",
            strings.crop_right
        )
    );
    ui.set_crop_left("0".into());
    ui.set_crop_right("0".into());
    ui.set_crop_top("90".into());
    ui.set_crop_bottom("5".into());
    ui.invoke_crop_accept();
    assert_eq!(
        ui.get_crop_problem().as_str(),
        i18n::fill(
            &i18n::fill(strings.crop_err_pair, "first", strings.crop_top),
            "second",
            strings.crop_bottom
        )
    );
    assert_eq!(revision(&app), before, "nothing changed while it was wrong");
    // Cancel changes nothing.
    ui.invoke_crop_cancel();
    assert!(!ui.get_crop_open());
    assert_eq!(revision(&app), before);
    // A good crop: one decimal, one step of undo.
    ui.invoke_format(18);
    ui.set_crop_left("25".into());
    ui.set_crop_top("12.5".into());
    ui.set_crop_right("25".into());
    ui.set_crop_bottom("50".into());
    ui.invoke_crop_accept();
    assert!(!ui.get_crop_open());
    assert_eq!(
        with_doc(&app, |tab| tab.view.picture_crop()),
        Some([0.25, 0.125, 0.25, 0.5])
    );
    // The dialog shows the crop that is in place.
    ui.invoke_format(18);
    assert_eq!(ui.get_crop_left().as_str(), "25");
    assert_eq!(ui.get_crop_top().as_str(), "12.5");
    assert_eq!(ui.get_crop_right().as_str(), "25");
    assert_eq!(ui.get_crop_bottom().as_str(), "50");
    // OK on the same values changes nothing.
    let before = revision(&app);
    ui.invoke_crop_accept();
    assert!(!ui.get_crop_open());
    assert_eq!(revision(&app), before);
    ui.invoke_edit_undo();
    assert_eq!(
        with_doc(&app, |tab| tab.view.picture_crop()),
        Some([0.0; 4])
    );
    // With the caret in the text, the item is off and the dialog stays shut.
    with_doc(&app, |tab| {
        let at = tab.view.document().start().unwrap();
        tab.view.go_to(&at);
    });
    writer_ui::after_move(ui, &mut app.shell.borrow_mut());
    assert!(!ui.get_doc_picture());
    ui.invoke_format(18);
    assert!(!ui.get_crop_open());
}

#[test]
fn the_wrap_side_of_a_picture_follows_its_layout() {
    let app = app();
    let ui = &app.ui;
    with_picture(&app);
    ui.invoke_format(51);
    assert_eq!(ui.get_doc_wrap_side(), 0);
    ui.invoke_format(58);
    assert_eq!(
        with_doc(&app, |tab| tab.view.wrap_side()),
        Some(WrapText::Right)
    );
    assert_eq!(ui.get_doc_wrap_side(), 2);
    ui.invoke_edit_undo();
    assert_eq!(ui.get_doc_wrap_side(), 0);
}

/// The window position, in logical pixels, of a point of the view's pixels.
fn window_at(app: &App, (x, y): (f64, f64)) -> slint::LogicalPosition {
    let pane = ElementHandle::find_by_element_id(&app.ui, "AppWindow::editor-pane")
        .next()
        .expect("the document pane");
    let origin = pane.absolute_position();
    let scale = f64::from(app.ui.window().scale_factor());
    slint::LogicalPosition::new(origin.x + (x / scale) as f32, origin.y + (y / scale) as f32)
}

/// Where the selected object's bottom right corner is, in the view's pixels.
fn bottom_right(app: &App) -> (f64, f64) {
    with_doc(app, |tab| {
        let (w, h, _) = tab.view.size();
        let mut y = 0.0;
        while y < f64::from(h) {
            let mut x = 0.0;
            while x < f64::from(w) {
                if tab.view.handle_at(x, y) == Some(Handle::Corner(Corner::BottomRight)) {
                    return (x, y);
                }
                x += 3.0;
            }
            y += 3.0;
        }
        panic!("the selected box has a bottom right corner on screen");
    })
}

fn drag_corner(app: &App, shift: bool) -> (i64, i64) {
    let ui = &app.ui;
    let (cx, cy) = bottom_right(app);
    let window = ui.window();
    let from = window_at(app, (cx, cy));
    window.dispatch_event(WindowEvent::PointerMoved { position: from });
    window.dispatch_event(WindowEvent::PointerPressed {
        position: from,
        button: PointerEventButton::Left,
    });
    // Shift is pressed after the button, as a user does (before it, a
    // click would extend the selection).
    assert!(with_doc(app, |tab| tab.view.is_resizing()));
    if shift {
        window.dispatch_event(WindowEvent::KeyPressed {
            text: slint::SharedString::from(Key::Shift),
        });
    }
    // Two moves, so that the key state of the first is in place.
    for step in [15.0, 30.0] {
        window.dispatch_event(WindowEvent::PointerMoved {
            position: window_at(app, (cx + step, cy)),
        });
    }
    window.dispatch_event(WindowEvent::PointerReleased {
        position: window_at(app, (cx + 30.0, cy)),
        button: PointerEventButton::Left,
    });
    if shift {
        window.dispatch_event(WindowEvent::KeyReleased {
            text: slint::SharedString::from(Key::Shift),
        });
    }
    with_doc(app, |tab| {
        tab.view.selected_object().expect("still selected").size
    })
}

#[test]
fn shift_while_dragging_a_text_box_corner_keeps_its_proportions() {
    let app = app();
    let ui = &app.ui;
    with_box(&app);
    // Some text, so that the box has a height of its own.
    type_text(ui, "one");
    key(ui, Key::Escape);
    let start = with_doc(&app, |tab| tab.view.selected_object().unwrap().size);
    // Free: the width grows.
    let free = drag_corner(&app, false);
    assert!(free.0 > start.0, "{start:?} {free:?}");
    ui.invoke_edit_undo();
    let start = with_doc(&app, |tab| tab.view.selected_object().unwrap().size);
    // With Shift: the proportions stay.
    let kept = drag_corner(&app, true);
    assert!(kept.0 > start.0, "{start:?} {kept:?}");
    let before = start.0 as f64 / start.1 as f64;
    let after = kept.0 as f64 / kept.1 as f64;
    // Without Shift the proportions had changed.
    assert!(
        (free.0 as f64 / free.1 as f64 - before).abs() > before * 0.05,
        "{start:?} {free:?}"
    );
    assert!((before - after).abs() < before * 0.03, "{start:?} {kept:?}");
}

// --- Comments: replies, resolved threads, notes and text boxes ---

/// A document "alpha beta" with a comment on "beta" from `Cy`; the panel is
/// open and the caret is in the comment's text.
fn commented(app: &App) {
    let ui = &app.ui;
    new_writer(app);
    set_reviewer(app, "Cy", "C");
    type_text(ui, "alpha beta");
    ui.invoke_review(9);
    ui.set_prompt_text("first".into());
    ui.invoke_prompt_accept();
    assert!(ui.get_comments_open());
    // Into the comment's text, as a click on its row does.
    ui.invoke_comment_clicked(0);
}

fn comment_texts(app: &App) -> Vec<(String, Option<i64>, bool)> {
    with_doc(app, |tab| {
        tab.view
            .comments()
            .into_iter()
            .map(|c| (c.text, c.parent, c.resolved))
            .collect()
    })
}

#[test]
fn a_reply_and_a_resolve_go_through_the_panel_and_the_review_menu() {
    review::fix_clock(Some("2033-01-02T03:04:05Z"));
    let app = app();
    let ui = &app.ui;
    commented(&app);
    let strings = app.shell.borrow().language.strings();
    let rows = ui.get_comments();
    assert_eq!(rows.row_count(), 1);
    let first = rows.row_data(0).unwrap();
    assert!(!first.reply && !first.resolved && first.can_reply);
    // The panel's reply link asks for the text; cancel and empty add nothing.
    ui.invoke_comment_reply(0);
    assert!(ui.get_prompt_open() && ui.get_prompt_multiline());
    assert_eq!(ui.get_prompt_title().as_str(), strings.doc_comment_reply);
    assert_eq!(ui.get_prompt_text().as_str(), "");
    ui.invoke_prompt_cancel();
    ui.invoke_comment_reply(0);
    ui.set_prompt_text("  ".into());
    ui.invoke_prompt_accept();
    assert_eq!(comment_texts(&app).len(), 1);
    ui.invoke_comment_reply(0);
    ui.set_prompt_text("answer".into());
    ui.invoke_prompt_accept();
    let id = with_doc(&app, |tab| tab.view.comments()[0].id);
    let list = with_doc(&app, |tab| tab.view.comments());
    assert_eq!(list.len(), 2);
    assert_eq!(list[1].text, "answer");
    assert_eq!(list[1].parent, Some(id));
    assert_eq!(list[1].author, "Cy");
    assert_eq!(list[1].date.as_deref(), Some("2033-01-02T03:04:05Z"));
    // The panel shows the reply under its first comment, as a reply, with
    // its own author and date and the links of any comment.
    let rows = ui.get_comments();
    assert_eq!(rows.row_count(), 2);
    let reply = rows.row_data(1).unwrap();
    assert!(reply.reply && !reply.resolved && reply.can_reply);
    assert!(reply.can_edit && reply.can_delete);
    assert_eq!(reply.author.as_str(), "Cy");
    assert_eq!(reply.date.as_str(), "2033-01-02 03:04");
    assert_eq!(reply.text.as_str(), "answer");
    assert!(!rows.row_data(0).unwrap().reply);
    // Edit and delete work for the reply.
    ui.invoke_comment_edit(1);
    assert_eq!(ui.get_prompt_text().as_str(), "answer");
    ui.set_prompt_text("better".into());
    ui.invoke_prompt_accept();
    assert_eq!(comment_texts(&app)[1].0, "better");
    ui.invoke_comment_delete(1);
    assert_eq!(comment_texts(&app).len(), 1);
    ui.invoke_edit_undo();
    assert_eq!(comment_texts(&app).len(), 2);
    // Resolve from the panel: the whole thread, drawn as resolved; again
    // opens it.
    ui.invoke_comment_resolve(1);
    assert!(comment_texts(&app).iter().all(|c| c.2));
    let rows = ui.get_comments();
    assert!(rows.row_data(0).unwrap().resolved && rows.row_data(1).unwrap().resolved);
    ui.invoke_comment_resolve(0);
    assert!(comment_texts(&app).iter().all(|c| !c.2));
    assert!(!ui.get_comments().row_data(0).unwrap().resolved);
    ui.invoke_edit_undo();
    assert!(comment_texts(&app).iter().all(|c| c.2));
    ui.invoke_edit_undo();
    // The Review menu works on the comment at the caret: the caret is in
    // the comment's text (put there by a click on its row).
    ui.invoke_comment_clicked(0);
    assert!(ui.get_doc_can_reply());
    assert_eq!(ui.get_doc_thread(), 0);
    ui.invoke_review(11);
    assert!(ui.get_prompt_open());
    assert_eq!(ui.get_prompt_title().as_str(), strings.doc_comment_reply);
    ui.set_prompt_text("via the menu".into());
    ui.invoke_prompt_accept();
    let list = comment_texts(&app);
    assert_eq!(list.len(), 3);
    assert_eq!(list[2], ("via the menu".to_owned(), Some(id), false));
    ui.invoke_review(12);
    assert!(comment_texts(&app).iter().all(|c| c.2));
    assert_eq!(ui.get_doc_thread(), 1);
    ui.invoke_review(12);
    assert!(comment_texts(&app).iter().all(|c| !c.2));
    assert_eq!(ui.get_doc_thread(), 0);
    // With the caret out of every comment, both items are off and do nothing.
    with_doc(&app, |tab| {
        let at = tab.view.document().start().unwrap();
        tab.view.go_to(&at);
    });
    writer_ui::after_move(ui, &mut app.shell.borrow_mut());
    assert!(!ui.get_doc_can_reply());
    assert_eq!(ui.get_doc_thread(), -1);
    let before = revision(&app);
    ui.invoke_review(11);
    ui.invoke_review(12);
    assert!(!ui.get_prompt_open());
    assert_eq!(revision(&app), before);
    // Deleting the first comment takes its replies with it.
    ui.invoke_comment_delete(0);
    assert!(comment_texts(&app).is_empty());
    review::fix_clock(None);
}

#[test]
fn the_links_of_a_comment_card_stay_inside_the_card_in_every_language() {
    let app = app();
    let ui = &app.ui;
    commented(&app);
    // A thread with a reply and a resolved thread, with long text.
    ui.invoke_comment_reply(0);
    ui.set_prompt_text("a reply that is long enough to wrap onto a second line of the card".into());
    ui.invoke_prompt_accept();
    ui.invoke_comment_resolve(0);
    ui.invoke_review(9);
    ui.set_prompt_text("another comment".into());
    ui.invoke_prompt_accept();
    assert_eq!(ui.get_comments().row_count(), 3);
    // The panel slides open; once it has, a frame has made the rows.
    for language in Language::ALL {
        ui.invoke_set_language(language.index() as i32);
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(500));
        slint::platform::update_timers_and_animations();
        let rows: Vec<_> = ElementHandle::find_by_element_type_name(ui, "CommentRow").collect();
        let links: Vec<_> = ElementHandle::find_by_element_type_name(ui, "ActionLink").collect();
        assert_eq!(rows.len(), 3, "{}", language.tag());
        // Reply and resolve on the two cards that start threads, edit and
        // delete on all three, reply on the reply card.
        assert!(links.len() >= 8, "{} {}", language.tag(), links.len());
        for link in &links {
            let (at, size) = (link.absolute_position(), link.size());
            let card = rows
                .iter()
                .find(|row| {
                    let (r_at, r_size) = (row.absolute_position(), row.size());
                    at.y >= r_at.y - 0.5 && at.y + size.height <= r_at.y + r_size.height + 0.5
                })
                .unwrap_or_else(|| panic!("a card holds the link at {at:?} in {}", language.tag()));
            let (r_at, r_size) = (card.absolute_position(), card.size());
            assert!(
                at.x >= r_at.x && at.x + size.width <= r_at.x + r_size.width,
                "{}: link {at:?} {size:?} card {r_at:?} {r_size:?}",
                language.tag()
            );
        }
    }
}

#[test]
fn a_comment_made_in_a_footnote_is_reached_from_the_panel() {
    review::fix_clock(Some("2033-02-03T04:05:06Z"));
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    set_reviewer(&app, "Cy", "C");
    type_text(ui, "body");
    ui.invoke_format(14);
    assert_eq!(ui.get_doc_story(), 2);
    type_text(ui, "note words");
    assert!(ui.get_doc_can_comment(), "a note takes comments");
    ui.invoke_review(9);
    assert!(ui.get_prompt_open());
    ui.set_prompt_text("about the note".into());
    ui.invoke_prompt_accept();
    let list = with_doc(&app, |tab| tab.view.comments());
    assert_eq!(list.len(), 1);
    assert!(matches!(
        list[0].range.as_ref().unwrap().0.path.story,
        StoryId::Footnote(_)
    ));
    assert!(ui.get_comments_open());
    // Back in the body, a click on the row takes the caret into the note.
    ui.invoke_format(42);
    assert_eq!(ui.get_doc_story(), 0);
    assert!(with_doc(&app, |tab| tab.view.in_note().is_none()));
    ui.invoke_comment_clicked(0);
    assert!(with_doc(&app, |tab| tab.view.in_note().is_some()));
    assert_eq!(ui.get_doc_story(), 2);
    assert_eq!(with_doc(&app, |tab| tab.view.selected_text()), "words");
    // The menu items work there, and a reply is made in the note's thread.
    assert!(ui.get_doc_can_reply());
    ui.invoke_review(11);
    ui.set_prompt_text("noted".into());
    ui.invoke_prompt_accept();
    assert_eq!(comment_texts(&app).len(), 2);
    assert_eq!(ui.get_comments().row_count(), 2);
    review::fix_clock(None);
}

#[test]
fn a_comment_made_in_a_text_box_is_reached_from_the_panel() {
    review::fix_clock(Some("2033-03-04T05:06:07Z"));
    let app = app();
    let ui = &app.ui;
    let story = with_box(&app);
    set_reviewer(&app, "Cy", "C");
    type_text(ui, "box words");
    assert_eq!(ui.get_doc_story(), 3);
    assert!(ui.get_doc_can_comment(), "a text box takes comments");
    ui.invoke_review(9);
    ui.set_prompt_text("about the box".into());
    ui.invoke_prompt_accept();
    let list = with_doc(&app, |tab| tab.view.comments());
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].range.as_ref().unwrap().0.path.story, story);
    // Out of the box (the selected box, then nothing), to the body's start.
    key(ui, Key::Escape);
    key(ui, Key::Escape);
    with_doc(&app, |tab| {
        let at = tab.view.document().start().unwrap();
        tab.view.go_to(&at);
        assert_eq!(tab.view.in_text_box(), None);
    });
    writer_ui::after_move(ui, &mut app.shell.borrow_mut());
    ui.invoke_comment_clicked(0);
    assert_eq!(with_doc(&app, |tab| tab.view.in_text_box()), Some(story));
    assert_eq!(with_doc(&app, |tab| tab.view.selected_text()), "words");
    review::fix_clock(None);
}

// --- Review: formatting and row changes walked from the menu ---

fn select_range(app: &App, from: usize, to: usize) {
    with_doc(app, |tab| {
        let start = tab.view.document().start().unwrap();
        let mut a = start.clone();
        let mut b = start;
        a.offset = from;
        b.offset = to;
        tab.view.set_selection(a, b);
    });
    writer_ui::after_move(&app.ui, &mut app.shell.borrow_mut());
}

fn first_run_bold(app: &App) -> bool {
    with_doc(app, |tab| {
        tab.view
            .document()
            .paragraph(&aster_writer::Path::body(0))
            .unwrap()
            .runs[0]
            .look
            .bold
    })
}

#[test]
fn a_tracked_formatting_change_is_walked_accepted_and_rejected_from_the_menu() {
    review::fix_clock(Some("2033-04-05T06:07:08Z"));
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    set_reviewer(&app, "Cy", "C");
    type_text(ui, "hello world");
    ui.invoke_review(8);
    assert!(ui.get_doc_tracking());
    select_range(&app, 0, 5);
    assert!(with_doc(&app, |tab| tab.run(Command::Bold)));
    writer_ui::after_edit(ui, &mut app.shell.borrow_mut());
    assert!(first_run_bold(&app));
    // The change is there to review: the items are on and walk to it.
    assert!(ui.get_doc_has_changes());
    assert!(with_doc(&app, |tab| tab.view.has_tracked_changes()));
    with_doc(&app, |tab| {
        let end = tab.view.document().end().unwrap();
        tab.view.go_to(&end);
    });
    writer_ui::after_move(ui, &mut app.shell.borrow_mut());
    ui.invoke_review(1);
    assert!(with_doc(&app, |tab| tab.view.has_selection()));
    ui.invoke_review(2);
    assert!(with_doc(&app, |tab| tab.view.has_selection()));
    // Reject: the text is plain again; one step of undo brings it back.
    ui.invoke_review(4);
    assert!(!first_run_bold(&app));
    assert!(!ui.get_doc_has_changes());
    ui.invoke_edit_undo();
    assert!(first_run_bold(&app));
    assert!(ui.get_doc_has_changes());
    // Accept: bold stays, the change is gone.
    ui.invoke_review(2);
    ui.invoke_review(3);
    assert!(first_run_bold(&app));
    assert!(!ui.get_doc_has_changes());
    ui.invoke_edit_undo();
    assert!(ui.get_doc_has_changes());
    // All of them at once.
    ui.invoke_review(6);
    assert!(!first_run_bold(&app));
    assert!(!ui.get_doc_has_changes());
    review::fix_clock(None);
}

fn table_rows(app: &App) -> usize {
    with_doc(app, |tab| {
        tab.view
            .document()
            .body
            .blocks
            .iter()
            .find_map(|b| b.as_table())
            .map_or(0, |t| t.rows.len())
    })
}

#[test]
fn tracked_row_changes_are_walked_accepted_and_rejected_from_the_menu() {
    review::fix_clock(Some("2033-05-06T07:08:09Z"));
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    set_reviewer(&app, "Cy", "C");
    ui.invoke_format(10);
    ui.set_table_rows("2".into());
    ui.set_table_columns("2".into());
    ui.invoke_table_accept();
    assert_eq!(table_rows(&app), 2);
    ui.invoke_review(8);
    assert!(ui.get_doc_tracking());
    let in_row = |row: usize| {
        with_doc(&app, |tab| {
            let table = tab
                .view
                .document()
                .body
                .blocks
                .iter()
                .position(|b| b.as_table().is_some())
                .unwrap();
            let at =
                aster_writer::Pos::new(aster_writer::Path::body(table).cell_block(row, 0, 0), 0);
            tab.view.go_to(&at);
        });
        writer_ui::after_move(ui, &mut app.shell.borrow_mut());
    };
    // An inserted row is a tracked change: reject takes it out again.
    in_row(0);
    ui.invoke_format(31);
    assert_eq!(table_rows(&app), 3);
    assert!(ui.get_doc_has_changes());
    in_row(0);
    ui.invoke_review(2);
    ui.invoke_review(4);
    assert_eq!(table_rows(&app), 2);
    assert!(!ui.get_doc_has_changes());
    ui.invoke_edit_undo();
    assert_eq!(table_rows(&app), 3);
    // Accepted, the row stays and is no change.
    in_row(0);
    ui.invoke_review(2);
    ui.invoke_review(3);
    assert_eq!(table_rows(&app), 3);
    assert!(!ui.get_doc_has_changes());
    // A deleted row stays, marked, until the change is accepted.
    in_row(1);
    ui.invoke_format(34);
    assert!(ui.get_doc_has_changes());
    assert_eq!(table_rows(&app), 3);
    in_row(0);
    ui.invoke_review(2);
    ui.invoke_review(3);
    assert_eq!(table_rows(&app), 2);
    assert!(!ui.get_doc_has_changes());
    // Rejected, the deleted row is back and plain.
    ui.invoke_edit_undo();
    assert_eq!(table_rows(&app), 3);
    in_row(0);
    ui.invoke_review(2);
    ui.invoke_review(4);
    assert_eq!(table_rows(&app), 3);
    assert!(!ui.get_doc_has_changes());
    review::fix_clock(None);
}

#[test]
fn every_language_has_the_words_for_the_objects_and_the_comment_threads() {
    for language in Language::ALL {
        let s = language.strings();
        for text in [
            s.format_text_box,
            s.wrap_side_menu,
            s.wrap_both,
            s.wrap_left,
            s.wrap_right,
            s.wrap_largest,
            s.menu_crop_picture,
            s.crop_title,
            s.crop_left,
            s.crop_top,
            s.crop_right,
            s.crop_bottom,
            s.crop_hint,
            s.crop_err_number,
            s.crop_err_range,
            s.crop_err_pair,
            s.crop_err_refused,
            s.comment_reply,
            s.comment_resolve,
            s.comment_reopen,
            s.comment_resolved_tag,
            s.doc_comment_reply,
            s.review_reply,
        ] {
            assert!(!text.is_empty(), "{}", language.tag());
        }
        // The layout group and the sides are told apart in every language.
        assert_ne!(s.picture_wrap, s.wrap_side_menu, "{}", language.tag());
    }
}
