//! Where the parts of Writer batch 7 meet, through the view: tracked table
//! and object deletions, bookmarks, hidden text and the anchor mark.

use super::*;
use aster_writer::edit::{ShapeKind, same_content};
use aster_writer::track::ChangeKind;
use aster_writer::{
    Drawing, DrawingContent, Float, FloatAt, FloatAxis, FloatFrom, Graphic, Wrap, WrapText,
};

const PT: i64 = 12_700;

fn png() -> Arc<[u8]> {
    // A 1 by 1 pixel PNG file.
    Arc::from(vec![
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f,
        0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0x64,
        0x60, 0xf8, 0x5f, 0x0f, 0x00, 0x02, 0x87, 0x01, 0x80, 0xeb, 0x47, 0xba, 0x92, 0x00, 0x00,
        0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ])
}

fn tracking(document: Document) -> DocView {
    let mut view = view_of(document);
    view.set_reviewer("Rae Reviewer", "RR");
    view.set_review_date(Some("2024-07-01T12:00:00Z"));
    assert!(view.set_tracking(true));
    view
}

fn kinds(view: &DocView) -> Vec<ChangeKind> {
    view.changes().into_iter().map(|c| c.kind).collect()
}

fn select_object(view: &mut DocView, at: Pos) {
    let end = Pos::new(at.path.clone(), at.offset + aster_writer::OBJECT.len());
    view.set_selection(at, end);
}

// ---------------------------------------------------------------------------
// Item 4: deleting a table while tracking
// ---------------------------------------------------------------------------

#[test]
fn a_table_deleted_while_tracking_stays_as_one_change_and_is_one_step_of_undo() {
    let original = doc(vec![
        pb("alpha"),
        table(&[&["a1", "a2"], &["b1", "b2"]]),
        pb("end"),
    ]);
    let mut view = tracking(original.clone());
    let before = view.document().clone();
    view.set_selection(cell_pos(1, 1, 0, 1), cell_pos(1, 1, 0, 1));
    assert!(view.can_delete_table());
    assert!(view.delete_table());
    assert_eq!(kinds(&view), [ChangeKind::TableDeleted]);
    assert!(
        view.document()
            .block(&Path::body(1))
            .unwrap()
            .as_table()
            .is_some()
    );
    assert!(view.undo());
    assert!(same_content(view.document(), &before));
    assert!(view.changes().is_empty());
    assert!(view.redo());
    assert_eq!(kinds(&view), [ChangeKind::TableDeleted]);
    // Rejecting from a cell brings the table back as it was.
    view.set_selection(cell_pos(1, 0, 1, 0), cell_pos(1, 0, 1, 0));
    assert!(view.reject_changes());
    assert!(same_content(view.document(), &before));
    // Without tracking the table goes.
    view.set_tracking(false);
    view.set_selection(cell_pos(1, 0, 0, 0), cell_pos(1, 0, 0, 0));
    assert!(view.delete_table());
    assert!(
        view.document()
            .block(&Path::body(1))
            .unwrap()
            .as_table()
            .is_none()
    );
    // Nothing to delete outside a table.
    view.set_selection(pos(0, 1), pos(0, 1));
    assert!(!view.can_delete_table());
    assert!(!view.delete_table());
}

// ---------------------------------------------------------------------------
// Item 5: Delete and Backspace over a whole bookmark
// ---------------------------------------------------------------------------

fn names(view: &DocView) -> Vec<String> {
    view.bookmarks(true).into_iter().map(|b| b.name).collect()
}

fn with_bookmark(text: &str, from: usize, to: usize) -> DocView {
    let mut view = view_of(doc(vec![pb(text)]));
    view.set_selection(pos(0, from), pos(0, to));
    assert_eq!(view.add_bookmark("Mine"), Ok(true));
    view
}

#[test]
fn delete_and_backspace_over_the_whole_text_of_a_bookmark_take_the_bookmark_with_it() {
    // A selection, by Delete and by Backspace.
    let mut view = with_bookmark("one two three", 4, 7);
    view.set_selection(pos(0, 4), pos(0, 7));
    assert!(view.delete_forward(Unit::Cluster));
    assert!(names(&view).is_empty());
    assert_eq!(view.document().plain_text(), "one  three");
    let mut view = with_bookmark("one two three", 4, 7);
    view.set_selection(pos(0, 7), pos(0, 4));
    assert!(view.backspace(Unit::Cluster));
    assert!(names(&view).is_empty());
    // Cut.
    let mut view = with_bookmark("one two three", 4, 7);
    view.set_selection(pos(0, 4), pos(0, 7));
    assert!(view.cut().is_some());
    assert!(names(&view).is_empty());
    // One character bookmarked: the caret deletes it.
    let mut view = with_bookmark("a b c", 2, 3);
    view.set_selection(pos(0, 3), pos(0, 3));
    assert!(view.backspace(Unit::Cluster));
    assert!(names(&view).is_empty());
    let mut view = with_bookmark("a b c", 2, 3);
    view.set_selection(pos(0, 2), pos(0, 2));
    assert!(view.delete_forward(Unit::Cluster));
    assert!(names(&view).is_empty());
    // Undo brings text and bookmark back.
    assert!(view.undo());
    assert_eq!(names(&view), ["Mine"]);
    assert_eq!(view.document().plain_text(), "a b c");
}

#[test]
fn a_bookmark_that_is_only_partly_deleted_stays_and_so_does_one_deleted_while_tracking() {
    let mut view = with_bookmark("one two three", 4, 7);
    view.set_selection(pos(0, 4), pos(0, 6));
    assert!(view.delete_forward(Unit::Cluster));
    assert_eq!(names(&view), ["Mine"]);
    // A caret deleting one character of a longer bookmark.
    let mut view = with_bookmark("one two three", 4, 7);
    view.set_selection(pos(0, 4), pos(0, 4));
    assert!(view.delete_forward(Unit::Cluster));
    assert_eq!(names(&view), ["Mine"]);
    // Text around it only.
    let mut view = with_bookmark("one two three", 4, 7);
    view.set_selection(pos(0, 3), pos(0, 8));
    assert!(view.delete_forward(Unit::Cluster));
    assert!(names(&view).is_empty());
    // Tracked: the text stays as a deletion, so does the bookmark.
    let mut view = with_bookmark("one two three", 4, 7);
    view.set_reviewer("Rae Reviewer", "RR");
    view.set_tracking(true);
    view.set_selection(pos(0, 4), pos(0, 7));
    assert!(view.delete_forward(Unit::Cluster));
    assert_eq!(names(&view), ["Mine"]);
}

// ---------------------------------------------------------------------------
// Item 6: the anchor mark, hidden text
// ---------------------------------------------------------------------------

#[test]
fn the_anchor_mark_is_for_a_selected_floating_picture_text_box_or_shape_only() {
    // An inline picture: none.
    let mut view = view_of(doc(vec![pb("ab"), pb("cd")]));
    view.set_selection(pos(0, 1), pos(0, 1));
    assert_eq!(view.insert_picture(png(), (40, 20), None), Ok(true));
    select_object(&mut view, pos(0, 1));
    assert!(view.selected_object().is_some_and(|o| o.inline));
    assert_eq!(view.anchor_mark(), None);
    // The same picture floating: a mark in the left margin at its line.
    assert!(view.set_picture_layout(aster_writer::edit::PictureLayout::Square));
    select_object(&mut view, pos(0, 1));
    assert!(view.selected_object().is_some_and(|o| !o.inline));
    let mark = view.anchor_mark().expect("a mark for a floating picture");
    assert_eq!(mark.page, 0);
    assert!(mark.x >= 1.0 && mark.size > 0.0 && mark.baseline > 0.0);
    // Nothing selected: none.
    view.set_selection(pos(1, 1), pos(1, 1));
    assert_eq!(view.anchor_mark(), None);
    // A text box (floating when it is made) and a shape.
    let mut view = view_of(doc(vec![pb("ab"), pb("cd")]));
    view.set_selection(pos(0, 1), pos(0, 1));
    assert!(view.insert_shape(ShapeKind::Rectangle));
    assert!(view.selected_object().is_some_and(|o| !o.inline));
    assert!(view.anchor_mark().is_some());
    view.set_selection(pos(1, 0), pos(1, 0));
    assert_eq!(view.anchor_mark(), None);
    let mut view = view_of(doc(vec![pb("ab"), pb("cd")]));
    view.set_selection(pos(0, 1), pos(0, 1));
    assert!(view.insert_text_box());
    assert!(view.leave_text_box());
    select_object(&mut view, pos(0, 1));
    assert!(view.selected_object().is_some());
    assert!(view.anchor_mark().is_some());
}

fn hidden_look() -> RunLook {
    RunLook {
        hidden: true,
        ..look()
    }
}

fn hidden_doc() -> Document {
    doc(vec![Block::paragraph(Paragraph {
        runs: vec![
            Run::text("open ", look()),
            Run::text("secret", hidden_look()),
            Run::text(" shut", look()),
        ],
        base: look(),
        mark: look(),
        ..Paragraph::default()
    })])
}

#[test]
fn text_typed_inside_hidden_text_is_hidden_too() {
    // Inside the hidden words and at their end.
    for offset in [8, 11] {
        let mut view = view_of(hidden_doc());
        assert!(view.set_show_marks(true));
        view.set_selection(pos(0, offset), pos(0, offset));
        assert!(view.type_text("X"));
        let p = view.document().paragraph(&Path::body(0)).unwrap();
        let typed = p
            .runs
            .iter()
            .find(|r| r.text.contains('X'))
            .expect("the typed text");
        assert!(typed.look.hidden, "typed at {offset}: {:?}", p.runs);
    }
    // Between a visible and a hidden run, the look is taken from the side
    // the text before the caret has (as for any run): visible.
    let mut view = view_of(hidden_doc());
    assert!(view.set_show_marks(true));
    view.set_selection(pos(0, 5), pos(0, 5));
    assert!(view.type_text("Y"));
    let p = view.document().paragraph(&Path::body(0)).unwrap();
    assert!(
        !p.runs
            .iter()
            .find(|r| r.text.contains('Y'))
            .unwrap()
            .look
            .hidden
    );
}

#[test]
fn a_search_and_a_word_count_take_in_hidden_text_only_while_it_is_shown() {
    let mut view = view_of(hidden_doc());
    let query = || DocQuery {
        pattern: "secret".to_owned(),
        ..DocQuery::default()
    };
    // Marks off: hidden text is not shown, so not found and not counted.
    assert!(!view.show_marks());
    assert_eq!(view.set_find(query()), 0);
    assert!(!view.counted_text(CountScope::Body).contains("secret"));
    assert!(!view.counted_text(CountScope::All).contains("secret"));
    // A match across the edge of the hidden text is not one either.
    let across = DocQuery {
        pattern: "open secret".to_owned(),
        ..DocQuery::default()
    };
    assert_eq!(view.set_find(across.clone()), 0);
    // Marks on: found, and the view can show the hit.
    assert!(view.set_show_marks(true));
    // The find in the bar follows the switch.
    assert_eq!(view.hit_count(), 1);
    assert_eq!(view.set_find(query()), 1);
    assert!(view.counted_text(CountScope::Body).contains("secret"));
    assert!(view.counted_text(CountScope::All).contains("secret"));
    assert!(view.layout().caret(view.hit(0).unwrap().0).is_some());
    assert_eq!(view.set_find(across), 1);
    // Off again: the bar's search drops the hit.
    view.set_find(query());
    assert!(view.set_show_marks(false));
    assert_eq!(view.hit_count(), 0);
}

// ---------------------------------------------------------------------------
// Item 7: objects deleted while tracking
// ---------------------------------------------------------------------------

fn floating() -> Float {
    Float {
        wrap_text: WrapText::BothSides,
        x: FloatAxis {
            from: FloatFrom::Margin,
            at: FloatAt::Offset(100 * PT),
        },
        y: FloatAxis {
            from: FloatFrom::Paragraph,
            at: FloatAt::Offset(5 * PT),
        },
        wrap: Wrap::None,
        behind: false,
        distance: [0; 4],
        polygon: None,
    }
}

fn graphic_block(text: &str, graphic: Graphic) -> Block {
    let drawing = Drawing {
        size: (120 * PT, 60 * PT),
        content: DrawingContent::Graphic(graphic),
        float: Some(floating()),
        alt: None,
        vml: false,
    };
    let mut p = paragraph(text);
    p.runs
        .push(Run::object(Inline::Drawing(Arc::new(drawing)), look()));
    Block::paragraph(p)
}

fn chart() -> Graphic {
    Graphic::Chart(Arc::new(aster_sheets::chart::Chart::default()))
}

#[test]
fn a_shape_group_and_chart_deleted_while_tracking_stay_as_deletions_that_nothing_can_change() {
    let group = Graphic::Group {
        group: Arc::new(aster_writer::graphic::Group {
            child_off: (0, 0),
            child_ext: (100, 100),
            children: Vec::new(),
        }),
        xform: aster_writer::graphic::Xform::default(),
    };
    let rectangle = Graphic::Shape(Arc::new(aster_writer::graphic::BoxShape {
        look: aster_writer::graphic::ShapeLook {
            geometry: aster_writer::graphic::Geometry::Preset {
                name: "rect".into(),
                adjust: vec![],
            },
            fill: Some([200, 0, 0, 255]),
            line: None,
        },
        xform: aster_writer::graphic::Xform::default(),
        fill_other: false,
        text_color: None,
    }));
    for graphic in [rectangle, group, chart()] {
        let original = doc(vec![graphic_block("anchor", graphic), pb("tail")]);
        let mut view = tracking(original.clone());
        let at = pos(0, 6);
        select_object(&mut view, at.clone());
        assert!(view.selected_object().is_some(), "selectable before");
        assert!(view.delete_forward(Unit::Cluster));
        // It is a tracked deletion: the text is as it was, a deletion is
        // listed, and the drawing is held by it, not by the line.
        assert!(!kinds(&view).is_empty());
        let p = view.document().paragraph(&Path::body(0)).unwrap();
        assert!(p.runs.iter().any(|r| matches!(
            &r.annotation,
            Some(aster_writer::Annotation::Deleted(d))
                if d.runs.iter().any(|r| matches!(&r.kind, Inline::Drawing(_)))
        )));
        assert!(!p.runs.iter().any(|r| matches!(&r.kind, Inline::Drawing(_))));
        // Nothing is left to select or to change.
        select_object(&mut view, at.clone());
        assert!(view.selected_object().is_none());
        let before = view.document().clone();
        assert!(!view.nudge_object(3, 3));
        assert!(!view.set_picture_layout(aster_writer::edit::PictureLayout::BehindText));
        assert!(!view.set_shape_fill(Some([1, 2, 3, 255])));
        assert!(!view.set_shape_line(None));
        assert!(!view.can_add_shape_text());
        assert!(!view.add_shape_text());
        assert!(same_content(view.document(), &before));
        // Rejecting brings the object back as it was.
        assert!(view.reject_all_changes());
        let mut expected = original.clone();
        expected.settings.track_changes = true;
        assert!(same_content(view.document(), &expected));
    }
}

#[test]
fn a_shape_inserted_while_tracking_is_removed_by_rejecting() {
    let original = doc(vec![pb("alpha"), pb("beta")]);
    let mut view = tracking(original.clone());
    view.set_selection(pos(0, 2), pos(0, 2));
    assert!(view.insert_shape(ShapeKind::Ellipse));
    assert!(!kinds(&view).is_empty());
    // The shape's fill and line are not recorded: the shape is inside its
    // insertion, so rejecting still takes all of it away.
    assert!(view.set_shape_fill(Some([9, 9, 9, 255])));
    assert!(view.set_shape_line(None));
    assert!(view.reject_all_changes());
    let mut expected = original.clone();
    expected.settings.track_changes = true;
    assert!(same_content(view.document(), &expected));
    assert!(view.changes().is_empty());
    // Fill and line of a shape that was there before: made without a record
    // (Word does not record them), so rejecting everything leaves them.
    let mut plain = view_of(doc(vec![pb("alpha"), pb("beta")]));
    plain.set_selection(pos(0, 2), pos(0, 2));
    assert!(plain.insert_shape(ShapeKind::Rectangle));
    plain.set_tracking(true);
    plain.set_reviewer("Rae Reviewer", "RR");
    assert!(plain.set_shape_fill(Some([7, 7, 7, 255])));
    assert!(plain.changes().is_empty(), "{:?}", plain.changes());
    assert!(!plain.reject_all_changes());
    assert_eq!(
        plain.shape_fill(),
        Some(aster_writer::edit::FillState::Solid([7, 7, 7, 255]))
    );
}

#[test]
fn a_change_about_an_object_says_so_and_a_change_about_text_does_not() {
    use aster_writer::track_object::ObjectKind;
    let mut view = tracking(doc(vec![graphic_block("anchor", chart()), pb("tail")]));
    // Delete the chart: a deletion of an object.
    select_object(&mut view, pos(0, 6));
    assert!(view.delete_forward(Unit::Cluster));
    let changes = view.changes();
    assert_eq!(changes.len(), 1);
    assert_eq!(view.change_object(&changes[0]), Some(ObjectKind::Chart));
    // Text deleted next to it is not about an object.
    view.set_selection(pos(1, 0), pos(1, 2));
    assert!(view.delete_forward(Unit::Cluster));
    let changes = view.changes();
    assert_eq!(changes.len(), 2);
    let objects: Vec<_> = changes.iter().map(|c| view.change_object(c)).collect();
    assert_eq!(objects, [Some(ObjectKind::Chart), None]);
    // A shape inserted while tracking: an insertion of an object.
    let mut view = tracking(doc(vec![pb("alpha"), pb("beta")]));
    view.set_selection(pos(0, 2), pos(0, 2));
    assert!(view.insert_shape(ShapeKind::Ellipse));
    let changes = view.changes();
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert_eq!(view.change_object(&changes[0]), Some(ObjectKind::Shape));
    // With the caret on it the status line can ask.
    select_object(&mut view, pos(0, 2));
    let at = view.change_at_caret().expect("the insertion");
    assert_eq!(view.change_object(&at), Some(ObjectKind::Shape));
}
