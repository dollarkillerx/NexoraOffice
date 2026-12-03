//! Tests of the text look commands, the anchor, shrinking text and find
//! and replace.

use std::sync::Arc;

use aster_slides::edit::TextPos;
use aster_slides::{
    Anchor, Frame, Geometry, LineSpacing, ParaSpace, Paragraph, Presentation, Role, Run, Shape,
    Slide, TextBody,
};

use super::*;

fn body(lines: &[&str]) -> TextBody {
    TextBody {
        paragraphs: lines
            .iter()
            .map(|line| Paragraph {
                runs: vec![Run::new(*line, 18.0)],
                end_size: 18.0,
                ..Paragraph::default()
            })
            .collect(),
        ..TextBody::default()
    }
}

fn shape(y: i64, height: i64, lines: &[&str]) -> Shape {
    let mut shape = Shape::new(
        Frame::new(500_000, y, 6_000_000, height),
        Geometry::Rect,
        Role::Shape,
    );
    shape.text = Some(body(lines));
    shape
}

fn view(slides: Vec<Vec<Shape>>, notes: &[Option<&str>]) -> SlideView {
    let slides = slides
        .into_iter()
        .zip(notes)
        .map(|(shapes, notes)| Slide {
            shapes,
            notes: notes.map(str::to_owned),
            ..Slide::default()
        })
        .collect();
    let mut view = SlideView::new(Arc::new(Presentation {
        slides,
        ..Presentation::default()
    }));
    view.resize(1000, 700, 1.0);
    view
}

fn text(view: &SlideView, slide: usize, shape: usize) -> String {
    view.presentation().slides[slide].shapes[shape]
        .text
        .as_ref()
        .unwrap()
        .plain_text()
}

fn select_all(view: &mut SlideView, shape: usize) {
    view.select_shape(shape);
}

#[test]
fn spacing_commands_change_the_paragraphs_and_the_look_reports_them() {
    let mut view = view(vec![vec![shape(0, 3_000_000, &["one", "two"])]], &[None]);
    select_all(&mut view, 0);
    let look = view.look().unwrap();
    assert_eq!(look.line_spacing, Some(LineSpacing::Percent(1.0)));
    assert_eq!(look.font, None);
    assert!(view.format(TextFormat::LineSpacing(LineSpacing::Percent(1.5))));
    assert!(view.format(TextFormat::SpaceBefore(6.0)));
    assert!(view.format(TextFormat::SpaceAfter(3.0)));
    let look = view.look().unwrap();
    assert_eq!(look.line_spacing, Some(LineSpacing::Percent(1.5)));
    assert_eq!(look.space_before, Some(ParaSpace::Points(6.0)));
    assert_eq!(look.space_after, Some(ParaSpace::Points(3.0)));
    // Only the second paragraph: the look of the whole shape is mixed.
    view.selection = Selection::Text {
        shape: 0,
        cell: None,
        anchor: TextPos::new(1, 0),
        caret: TextPos::new(1, 3),
    };
    assert!(view.format(TextFormat::LineSpacing(LineSpacing::Points(40.0))));
    select_all(&mut view, 0);
    assert_eq!(view.look().unwrap().line_spacing, None);
    assert!(!view.format(TextFormat::SpaceBefore(f32::NAN)));
    view.undo();
    assert_eq!(
        view.look().unwrap().line_spacing,
        Some(LineSpacing::Percent(1.5))
    );
}

#[test]
fn several_formats_are_one_step_of_undo() {
    let mut view = view(vec![vec![shape(0, 3_000_000, &["one", "two"])]], &[None]);
    select_all(&mut view, 0);
    let before = view.look().unwrap();
    let depth = view.depth();
    assert!(view.format_all(&[
        TextFormat::LineSpacing(LineSpacing::Points(24.0)),
        TextFormat::SpaceBefore(6.0),
        TextFormat::SpaceAfter(3.0),
    ]));
    assert_eq!(view.depth(), depth + 1);
    let look = view.look().unwrap();
    assert_eq!(look.line_spacing, Some(LineSpacing::Points(24.0)));
    assert_eq!(look.space_before, Some(ParaSpace::Points(6.0)));
    assert_eq!(look.space_after, Some(ParaSpace::Points(3.0)));
    assert_eq!(*view.selection(), Selection::Shape(0));
    // One undo takes back all three, one redo puts them back.
    assert!(view.undo());
    assert_eq!(view.look().unwrap(), before);
    assert_eq!(view.depth(), depth);
    assert!(view.redo());
    assert_eq!(
        view.look().unwrap().line_spacing,
        Some(LineSpacing::Points(24.0))
    );
    // Nothing to change: no step, false. Nothing selected: refused.
    assert!(!view.format_all(&[TextFormat::SpaceBefore(6.0)]));
    assert!(!view.format_all(&[]));
    assert_eq!(view.depth(), depth + 1);
    view.escape();
    assert!(!view.format_all(&[TextFormat::SpaceBefore(9.0)]));
}

#[test]
fn several_formats_on_text_with_a_caret_are_one_step_and_commit_a_composition() {
    let mut view = view(vec![vec![shape(0, 3_000_000, &["one", "two"])]], &[None]);
    view.select_shape(0);
    view.enter(false);
    let space = view.look().unwrap().space_before;
    view.ime(ImeEvent::Preedit {
        text: "ab".into(),
        cursor: Some((2, 2)),
    });
    assert!(view.is_composing());
    assert!(view.format_all(&[TextFormat::SpaceBefore(6.0), TextFormat::SpaceAfter(3.0)]));
    // The composition went into the text first.
    assert!(!view.is_composing());
    assert!(text(&view, 0, 0).contains("ab"));
    assert_eq!(
        view.look().unwrap().space_before,
        Some(ParaSpace::Points(6.0))
    );
    // One undo takes back both spaces and leaves the committed text.
    assert!(view.undo());
    assert_eq!(view.look().unwrap().space_before, space);
    assert!(text(&view, 0, 0).contains("ab"));
}

#[test]
fn lines_and_paragraphs_are_laid_out_with_their_spacing() {
    let mut view = view(
        vec![vec![shape(0, 3_000_000, &["alpha", "beta", "gamma"])]],
        &[None],
    );
    let gap = |view: &mut SlideView| {
        let laid = view.text_layout(0, None).unwrap();
        laid.paras[1].y - laid.paras[0].y
    };
    let single = gap(&mut view);
    select_all(&mut view, 0);
    view.format(TextFormat::LineSpacing(LineSpacing::Percent(2.0)));
    let double = gap(&mut view);
    assert!(double > single * 1.5, "{single} {double}");
    view.format(TextFormat::LineSpacing(LineSpacing::Percent(1.0)));
    view.format(TextFormat::SpaceBefore(20.0));
    let spaced = gap(&mut view);
    // 20 points at the scale of the page.
    assert!(spaced > single + 5.0, "{single} {spaced}");
    // The first paragraph takes no space before.
    let (_, per) = view.page();
    let top = view.text_layout(0, None).unwrap().paras[0].y;
    assert!((top - 45_720.0 * per).abs() < 0.01, "{top}");
}

#[test]
fn fonts_and_raised_text_are_formatted_and_toggled() {
    let mut view = view(vec![vec![shape(0, 3_000_000, &["H2O"])]], &[None]);
    select_all(&mut view, 0);
    assert!(view.format(TextFormat::Font("Georgia".into())));
    assert_eq!(view.look().unwrap().font.as_deref(), Some("Georgia"));
    assert!(!view.format(TextFormat::Font("  ".into())));
    view.selection = Selection::Text {
        shape: 0,
        cell: None,
        anchor: TextPos::new(0, 1),
        caret: TextPos::new(0, 2),
    };
    assert!(view.format(TextFormat::Subscript));
    assert!(view.look().unwrap().subscript);
    assert!(view.format(TextFormat::Superscript));
    let look = view.look().unwrap();
    assert!(look.superscript && !look.subscript);
    assert!(view.format(TextFormat::Superscript));
    assert!(!view.look().unwrap().superscript);
    let runs = &view.presentation().slides[0].shapes[0]
        .text
        .as_ref()
        .unwrap()
        .paragraphs[0]
        .runs;
    assert_eq!(runs.len(), 1);
    // A raised run is smaller and higher.
    view.format(TextFormat::Superscript);
    let style = super::super::run_style(
        &view.presentation().slides[0].shapes[0]
            .text
            .as_ref()
            .unwrap()
            .paragraphs[0]
            .runs[1],
        30.0,
    );
    assert!(style.size < 30.0 && style.rise > 0.0);
}

#[test]
fn any_colour_is_taken() {
    let mut view = view(vec![vec![shape(0, 3_000_000, &["red"])]], &[None]);
    select_all(&mut view, 0);
    assert!(view.format(TextFormat::Color(Some([0x12, 0x34, 0x56, 0xFF]))));
    assert_eq!(view.look().unwrap().color, Some([0x12, 0x34, 0x56, 0xFF]));
}

#[test]
fn the_anchor_is_set_for_the_selected_shape_with_undo() {
    let mut view = view(vec![vec![shape(0, 3_000_000, &["x"])]], &[None]);
    assert!(!view.can_set_anchor());
    select_all(&mut view, 0);
    assert!(view.can_set_anchor());
    assert_eq!(view.anchor(), Some(Anchor::Top));
    assert!(view.set_anchor(Anchor::Bottom));
    assert!(!view.set_anchor(Anchor::Bottom));
    assert_eq!(view.anchor(), Some(Anchor::Bottom));
    let low = view.text_layout(0, None).unwrap().paras[0].y;
    assert!(low > 100.0, "{low}");
    view.undo();
    assert_eq!(view.anchor(), Some(Anchor::Top));
}

#[test]
fn shrinking_text_is_worked_out_again_when_the_text_changes() {
    let mut small = shape(0, 450_000, &["short"]);
    small.text.as_mut().unwrap().shrink = true;
    let mut view = view(vec![vec![small]], &[None]);
    view.selection = Selection::Text {
        shape: 0,
        cell: None,
        anchor: TextPos::new(0, 5),
        caret: TextPos::new(0, 5),
    };
    assert!(view.type_text(" and then a great deal more words than a small frame can hold at full size, again and again"));
    let scale = |view: &SlideView| {
        let body = view.presentation().slides[0].shapes[0]
            .text
            .clone()
            .unwrap();
        (body.font_scale, body.line_reduction)
    };
    let (shrunk, reduction) = scale(&view);
    assert!(shrunk < 1.0, "{shrunk}");
    assert!(reduction > 0.0);
    // Deleting it all lets the text grow back.
    view.selection = Selection::Text {
        shape: 0,
        cell: None,
        anchor: TextPos::new(0, 5),
        caret: TextPos::new(0, 100),
    };
    assert!(view.delete(false));
    assert_eq!(scale(&view), (1.0, 0.0));
    view.undo();
    assert_eq!(scale(&view).0, shrunk);
}

fn finder() -> SlideView {
    let mut bold = shape(0, 1_000_000, &["Alpha beta ALPHA"]);
    bold.text
        .as_mut()
        .unwrap()
        .format(TextPos::new(0, 0), TextPos::new(0, 5), |r| r.bold = true);
    view(
        vec![
            vec![
                bold,
                shape(1_000_000, 1_000_000, &["alphabet", "第三季度 alpha"]),
            ],
            vec![shape(0, 1_000_000, &["nothing"])],
            vec![shape(0, 1_000_000, &["last alpha"])],
        ],
        &[None, Some("notes with Alpha\nsecond"), None],
    )
}

#[test]
fn matching_by_case_and_whole_word() {
    let o = FindOptions::default();
    assert_eq!(find::matches_in("Alpha alpha ALPHA", "alpha", o).len(), 3);
    let exact = FindOptions {
        case_sensitive: true,
        ..o
    };
    assert_eq!(
        find::matches_in("Alpha alpha ALPHA", "alpha", exact),
        vec![6..11]
    );
    let whole = FindOptions {
        whole_word: true,
        ..o
    };
    assert_eq!(
        find::matches_in("alphabet alpha", "alpha", whole),
        vec![9..14]
    );
    assert_eq!(find::matches_in("東京都 東京", "東京", whole).len(), 2);
    assert_eq!(find::matches_in("aaaa", "aa", o), [0..2, 2..4]);
    assert!(find::matches_in("x", "", o).is_empty());
}

#[test]
fn find_walks_through_slides_shapes_and_notes_and_wraps() {
    let mut view = finder();
    let o = FindOptions::default();
    assert_eq!(view.match_count("alpha", o), 6);
    let mut seen = Vec::new();
    for _ in 0..7 {
        seen.push(view.find("alpha", o, true).unwrap());
    }
    let places: Vec<(usize, String)> = seen
        .iter()
        .map(|m| {
            (
                m.slide,
                match &m.place {
                    MatchPlace::Shape { shape, start, .. } => format!("s{shape}:{}", start.offset),
                    MatchPlace::Notes { start, end } => format!("n{start}-{end}"),
                },
            )
        })
        .collect();
    assert_eq!(places[0], (0, "s0:0".into()));
    assert_eq!(places[1], (0, "s0:11".into()));
    assert_eq!(places[2], (0, "s1:0".into()));
    assert_eq!(places[3], (0, "s1:13".into()));
    assert_eq!(places[4], (1, "n11-16".into()));
    assert_eq!(places[5], (2, "s0:5".into()));
    // Wrapped around.
    assert_eq!(places[6], places[0]);
    assert_eq!(view.current(), 0);
    // Backwards from the first: the last one.
    let last = view.find("alpha", o, false).unwrap();
    assert_eq!(last.slide, 2);
    assert_eq!(view.current(), 2);
    assert!(view.find("zzz", o, true).is_none());
    assert_eq!(view.match_count("", o), 0);
}

#[test]
fn replace_keeps_the_look_of_the_first_character_and_is_one_step() {
    let mut view = finder();
    let o = FindOptions {
        case_sensitive: true,
        ..FindOptions::default()
    };
    assert!(!view.can_replace());
    assert!(!view.replace("x"));
    view.find("Alpha", o, true).unwrap();
    assert!(view.can_replace());
    assert!(view.replace("Omega"));
    assert_eq!(text(&view, 0, 0), "Omega beta ALPHA");
    let runs = &view.presentation().slides[0].shapes[0]
        .text
        .as_ref()
        .unwrap()
        .paragraphs[0]
        .runs;
    // Bold went with the word it replaced.
    assert_eq!(runs[0].text, "Omega");
    assert!(runs[0].bold && !runs[1].bold);
    assert!(!view.can_replace());
    view.undo();
    assert_eq!(text(&view, 0, 0), "Alpha beta ALPHA");

    // All of them across slides and notes, as one step.
    let o = FindOptions::default();
    assert_eq!(view.replace_all("alpha", "ω", o), 6);
    assert_eq!(text(&view, 0, 0), "ω beta ω");
    assert_eq!(text(&view, 0, 1), "ωbet\n第三季度 ω");
    assert_eq!(text(&view, 2, 0), "last ω");
    assert_eq!(
        view.presentation().slides[1].notes.as_deref(),
        Some("notes with ω\nsecond")
    );
    assert_eq!(view.match_count("alpha", o), 0);
    view.undo();
    assert_eq!(view.match_count("alpha", o), 6);
    view.redo();
    assert_eq!(view.match_count("alpha", o), 0);
    // A replacement that holds the query does not loop.
    assert_eq!(view.replace_all("ω", "ωω", o), 6);
}

#[test]
fn replacing_in_the_notes_goes_through_the_found_range() {
    let mut view = finder();
    view.go_to(1);
    let found = view.find("second", FindOptions::default(), true).unwrap();
    assert!(matches!(found.place, MatchPlace::Notes { .. }));
    assert!(view.replace("third"));
    assert_eq!(
        view.presentation().slides[1].notes.as_deref(),
        Some("notes with Alpha\nthird")
    );
}
