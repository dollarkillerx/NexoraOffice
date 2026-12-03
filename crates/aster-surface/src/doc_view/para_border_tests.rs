//! The paragraph borders command in the view.

use std::sync::Arc;

use aster_writer::{Block, Document, Margins, Paragraph, Path, Pos, Run, RunLook, Section, Story};

use super::*;
use crate::text_surface::ImeEvent;

fn look() -> RunLook {
    RunLook {
        size: 10.0,
        ..RunLook::default()
    }
}

fn pb(text: &str) -> Block {
    Block::paragraph(Paragraph {
        runs: vec![Run::text(text, look())],
        base: look(),
        mark: look(),
        ..Paragraph::default()
    })
}

fn lines(n: usize) -> Document {
    Document {
        body: Story {
            blocks: (0..n).map(|i| pb(&format!("line number {i}"))).collect(),
            part: None,
        },
        last_section: Arc::new(Section {
            page: (6_000, 4_000),
            margins: Margins {
                top: 400,
                right: 400,
                bottom: 400,
                left: 400,
                header: 200,
                footer: 200,
                gutter: 0,
            },
            ..Section::default()
        }),
        ..Document::default()
    }
}

fn view_of(document: Document) -> DocView {
    let mut view = DocView::new(document);
    view.resize(600, 500, 1.0);
    view.set_zoom(Zoom::Percent(100.0));
    view
}

fn body(block: usize, offset: usize) -> Pos {
    Pos::new(Path::body(block), offset)
}

fn red() -> ParaLine {
    ParaLine {
        style: ParaLineStyle::Dashed,
        width: 2.0,
        color: Some([255, 0, 0, 255]),
        distance: 3.0,
    }
}

#[test]
fn the_borders_are_set_asked_undone_and_redone_as_one_step() {
    let mut view = view_of(lines(3));
    view.set_selection(body(0, 0), body(1, 2));
    assert!(view.can_set_paragraph_borders());
    let patch = ParaBorderPatch {
        shading: Some(Some([9, 9, 9, 255])),
        left: Some(Some(red())),
        bottom: Some(Some(red())),
        ..ParaBorderPatch::default()
    };
    assert_eq!(view.set_paragraph_borders(patch), Ok(true));
    let now = view.paragraph_borders();
    assert_eq!(now.side(ParaSide::Left), ParaSideState::Line(red()));
    assert_eq!(now.side(ParaSide::Top), ParaSideState::None);
    assert_eq!(now.shading, ParaShadingState::Color([9, 9, 9, 255]));
    // The paragraph outside the selection has none: over all three, mixed.
    view.set_selection(body(0, 0), body(2, 0));
    assert_eq!(
        view.paragraph_borders().side(ParaSide::Left),
        ParaSideState::Mixed
    );
    assert_eq!(view.paragraph_borders().shading, ParaShadingState::Mixed);
    // The same again is no change and no step.
    view.set_selection(body(0, 0), body(1, 2));
    assert_eq!(view.set_paragraph_borders(patch), Ok(false));
    assert!(view.undo());
    assert_eq!(
        view.paragraph_borders().side(ParaSide::Left),
        ParaSideState::None
    );
    assert!(!view.can_undo());
    assert!(view.redo());
    assert_eq!(
        view.paragraph_borders().side(ParaSide::Bottom),
        ParaSideState::Line(red())
    );
}

#[test]
fn a_number_out_of_range_is_refused_even_while_composing() {
    let mut view = view_of(lines(1));
    view.set_selection(body(0, 0), body(0, 0));
    let bad = ParaBorderPatch {
        top: Some(Some(ParaLine {
            width: 7.0,
            ..red()
        })),
        ..ParaBorderPatch::default()
    };
    assert_eq!(
        view.set_paragraph_borders(bad),
        Err(ParaBorderError::Width(ParaSide::Top))
    );
    let far = ParaBorderPatch {
        between: Some(Some(ParaLine {
            distance: 40.0,
            ..red()
        })),
        ..ParaBorderPatch::default()
    };
    assert_eq!(
        view.set_paragraph_borders(far),
        Err(ParaBorderError::Distance(ParaSide::Between))
    );
    assert!(!view.can_undo());
}

#[test]
fn nothing_happens_while_an_input_method_composes() {
    let mut view = view_of(lines(1));
    view.set_selection(body(0, 0), body(0, 0));
    view.ime(ImeEvent::Preedit {
        text: "ni".to_owned(),
        cursor: Some((2, 2)),
    });
    assert!(view.is_composing());
    assert!(!view.can_set_paragraph_borders());
    let patch = ParaBorderPatch::boxed(Some(red()));
    assert_eq!(view.set_paragraph_borders(patch), Ok(false));
}

#[test]
fn while_tracking_it_is_a_formatting_change_that_rejecting_takes_back() {
    let mut view = view_of(lines(2));
    assert!(view.set_tracking(true));
    view.set_selection(body(0, 0), body(0, 0));
    let patch = ParaBorderPatch::boxed(Some(red()));
    assert_eq!(view.set_paragraph_borders(patch), Ok(true));
    assert!(view.has_tracked_changes());
    assert!(view.reject_all_changes());
    assert_eq!(
        view.paragraph_borders().side(ParaSide::Top),
        ParaSideState::None
    );
}

#[test]
fn the_box_shows_in_the_layout() {
    let mut view = view_of(lines(2));
    view.set_selection(body(0, 0), body(0, 0));
    let before = view.layout().caret(&body(1, 0)).unwrap().top;
    let patch = ParaBorderPatch::boxed(Some(ParaLine {
        style: ParaLineStyle::Double,
        width: 2.0,
        color: None,
        distance: 4.0,
    }));
    assert_eq!(view.set_paragraph_borders(patch), Ok(true));
    let after = view.layout().caret(&body(1, 0)).unwrap().top;
    assert!(after > before, "the box pushes the next paragraph down");
}
