//! Tests of the text formats of Slides batch 3 in the view: bullets and
//! numbering, indents, character formats, case, clearing, text box options,
//! copying a look, and the position of a find match.

use std::sync::Arc;

use aster_slides::edit::TextPos;
use aster_slides::format::Look;
use aster_slides::{
    AutoFit, BulletSize, Caps, CaseChange, Frame, Geometry, List, Role, Shape, TextBody,
    UnderlineKind,
};

use super::bullets::BulletChoice;
use super::charfmt::Strike;
use super::*;
use crate::slide_view::SlideView;
use crate::text_surface::ImeEvent;

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

fn blank_slide() -> SlideView {
    let bytes = aster_ooxml::pptx_save::blank::presentation(&NAMES);
    let presentation = aster_ooxml::pptx::read(bytes).unwrap();
    let mut view = SlideView::new(Arc::new(presentation));
    view.resize(1600, 1000, 1.0);
    view.render();
    assert!(view.add_slide(4));
    view
}

fn text_box(x: i64, y: i64, text: &str) -> Shape {
    let mut shape = Shape::new(
        Frame::new(x, y, 4_000_000, 1_200_000),
        Geometry::Rect,
        Role::Shape,
    );
    let mut body = TextBody::default();
    body.ensure_paragraph();
    let mut at = TextPos::default();
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            at = body.split(at);
        }
        at = body.insert(at, line);
    }
    shape.text = Some(body);
    shape
}

fn push(view: &mut SlideView, shape: Shape) -> usize {
    let index = view.current();
    let slide = &mut Arc::make_mut(&mut view.presentation).slides[index];
    slide.shapes.push(shape);
    let last = slide.shapes.len() - 1;
    view.forget(None);
    view.render();
    last
}

fn body(view: &SlideView, shape: usize) -> &TextBody {
    view.presentation().slides[view.current()].shapes[shape]
        .text
        .as_ref()
        .unwrap()
}

/// A shape of three lines selected as a whole.
fn three_lines() -> (SlideView, usize) {
    let mut view = blank_slide();
    let a = push(&mut view, text_box(500_000, 500_000, "one\ntwo\nthree"));
    view.select_shape(a);
    (view, a)
}

#[test]
fn bullets_and_numbering_apply_to_the_paragraphs_and_undo_as_one_step() {
    let (mut view, a) = three_lines();
    let depth = view.depth();
    assert!(view.set_bullet(BulletChoice::Number {
        scheme: "arabicPeriod".into(),
        start: 4,
    }));
    assert_eq!(view.depth(), depth + 1);
    let state = view.bullet_state().unwrap();
    assert_eq!(
        state.choice,
        Some(BulletChoice::Number {
            scheme: "arabicPeriod".into(),
            start: 4
        })
    );
    // A bullet with no margin hangs.
    let first = &body(&view, a).paragraphs[0];
    assert!(first.indent < 0 && first.margin > 0);
    assert!(view.set_bullet_color(Some([255, 0, 0, 255])));
    assert!(view.set_bullet_size(BulletSize::Percent(0.5)));
    let state = view.bullet_state().unwrap();
    assert_eq!(state.color, Some(Some([255, 0, 0, 255])));
    assert_eq!(state.size, Some(BulletSize::Percent(0.5)));
    // Nothing to change: no step.
    let depth = view.depth();
    assert!(!view.set_bullet_size(BulletSize::Percent(0.5)));
    assert_eq!(view.depth(), depth);
    // A scheme that does not exist is refused.
    assert!(!view.set_bullet(BulletChoice::Number {
        scheme: "bogus".into(),
        start: 1
    }));
    assert!(view.set_bullet(BulletChoice::None));
    assert_eq!(
        view.bullet_state().unwrap().choice,
        Some(BulletChoice::None)
    );
    assert!(view.undo());
    assert!(matches!(
        body(&view, a).paragraphs[0].list,
        Some(List::Number(..))
    ));
}

#[test]
fn a_bullet_on_one_paragraph_of_a_selection_shows_as_mixed() {
    let (mut view, a) = three_lines();
    let current = view.current();
    Arc::make_mut(&mut view.presentation).slides[current].shapes[a]
        .text
        .as_mut()
        .unwrap()
        .paragraphs[1]
        .list = Some(List::Char("-".into()));
    view.forget(None);
    assert_eq!(view.bullet_state().unwrap().choice, None);
}

#[test]
fn indents_are_clamped_and_reported() {
    let (mut view, a) = three_lines();
    assert!(view.set_indent(600_000, -300_000));
    assert_eq!(
        view.indent_state().unwrap().left,
        Some(600_000),
        "{:?}",
        view.indent_state()
    );
    assert_eq!(view.indent_state().unwrap().first_line, Some(-300_000));
    // A hanging indent cannot reach past the edge.
    assert!(view.set_indent(100_000, -900_000));
    let p = &body(&view, a).paragraphs[0];
    assert!(p.margin + p.indent >= 0);
    assert!(!view.set_indent(p.margin, p.indent));
}

#[test]
fn character_formats_act_on_the_whole_shape_and_report_their_state() {
    let (mut view, a) = three_lines();
    assert!(view.set_strike(Strike::Double));
    assert!(view.set_underline_kind(Some(UnderlineKind::Wavy)));
    assert!(view.set_char_spacing(3.0));
    assert!(view.set_highlight(Some([255, 255, 0, 255])));
    assert!(view.set_caps(Caps::Small));
    let state = view.char_state().unwrap();
    assert_eq!(state.strike, Some(Strike::Double));
    assert_eq!(state.underline, Some(Some(UnderlineKind::Wavy)));
    assert_eq!(state.spacing, Some(3.0));
    assert_eq!(state.highlight, Some(Some([255, 255, 0, 255])));
    assert_eq!(state.caps, Some(Caps::Small));
    for p in &body(&view, a).paragraphs {
        assert!(p.runs.iter().all(|r| r.strike && r.strike_double));
    }
    // Spacing is limited, and a number that is not one is refused.
    assert!(view.set_char_spacing(5_000.0));
    assert_eq!(view.char_state().unwrap().spacing, Some(1_000.0));
    assert!(!view.set_char_spacing(f32::NAN));
    // Clearing takes it all off, in one step.
    let depth = view.depth();
    assert!(view.clear_formatting());
    assert_eq!(view.depth(), depth + 1);
    let state = view.char_state().unwrap();
    assert_eq!(state.strike, Some(Strike::None));
    assert_eq!(state.underline, Some(None));
    assert_eq!(state.spacing, Some(0.0));
    assert_eq!(state.highlight, Some(None));
    assert_eq!(state.caps, Some(Caps::None));
    assert!(!view.clear_formatting());
    assert!(view.undo());
    assert_eq!(view.char_state().unwrap().strike, Some(Strike::Double));
}

#[test]
fn a_range_formats_only_its_part_and_the_state_goes_mixed() {
    let mut view = blank_slide();
    let a = push(&mut view, text_box(500_000, 500_000, "hello world"));
    view.selection = Selection::Text {
        shape: a,
        cell: None,
        anchor: TextPos::new(0, 0),
        caret: TextPos::new(0, 5),
    };
    assert!(view.set_strike(Strike::Single));
    assert_eq!(view.char_state().unwrap().strike, Some(Strike::Single));
    view.selection = Selection::Text {
        shape: a,
        cell: None,
        anchor: TextPos::new(0, 0),
        caret: TextPos::new(0, 11),
    };
    assert_eq!(view.char_state().unwrap().strike, None);
    let p = &body(&view, a).paragraphs[0];
    assert_eq!(p.runs.len(), 2);
    assert_eq!(p.runs[0].text, "hello");
    assert!(!p.runs[1].strike);
}

#[test]
fn a_caret_formats_the_word_it_is_in() {
    let mut view = blank_slide();
    let a = push(&mut view, text_box(500_000, 500_000, "hello world"));
    view.selection = Selection::Text {
        shape: a,
        cell: None,
        anchor: TextPos::new(0, 8),
        caret: TextPos::new(0, 8),
    };
    assert!(view.set_highlight(Some([1, 2, 3, 255])));
    let p = &body(&view, a).paragraphs[0];
    assert_eq!(p.runs[1].text, "world");
    assert_eq!(p.runs[1].highlight, Some([1, 2, 3, 255]));
    assert_eq!(p.runs[0].highlight, None);
}

#[test]
fn several_shapes_are_formatted_together() {
    let mut view = blank_slide();
    let a = push(&mut view, text_box(500_000, 500_000, "one"));
    let b = push(&mut view, text_box(500_000, 2_500_000, "two"));
    view.select_shapes(&[a, b]);
    let depth = view.depth();
    assert!(view.set_caps(Caps::All));
    assert_eq!(view.depth(), depth + 1);
    assert_eq!(body(&view, a).paragraphs[0].runs[0].caps, Caps::All);
    assert_eq!(body(&view, b).paragraphs[0].runs[0].caps, Caps::All);
}

#[test]
fn cells_are_formatted_through_the_table_selection() {
    let mut view = blank_slide();
    assert!(view.insert_table(2, 2));
    view.render();
    let table = view.selection().shape().unwrap();
    {
        let index = view.current();
        let slide = &mut Arc::make_mut(&mut view.presentation).slides[index];
        let cell = &mut slide.shapes[table].table.as_mut().unwrap().rows[0].cells[0];
        let text = cell.text.get_or_insert_with(Default::default);
        text.ensure_paragraph();
        text.insert(TextPos::default(), "cell text");
        view.forget(None);
    }
    assert!(view.set_strike(Strike::Single));
    let slide = &view.presentation().slides[view.current()];
    let cell = &slide.shapes[table].table.as_ref().unwrap().rows[0].cells[0];
    assert!(cell.text.as_ref().unwrap().paragraphs[0].runs[0].strike);
}

#[test]
fn change_of_case_keeps_the_formats_of_the_runs() {
    let mut view = blank_slide();
    let a = push(&mut view, text_box(500_000, 500_000, "hello world"));
    view.selection = Selection::Text {
        shape: a,
        cell: None,
        anchor: TextPos::new(0, 0),
        caret: TextPos::new(0, 5),
    };
    assert!(view.set_strike(Strike::Single));
    view.selection = Selection::Text {
        shape: a,
        cell: None,
        anchor: TextPos::new(0, 0),
        caret: TextPos::new(0, 11),
    };
    assert!(view.change_case(CaseChange::Upper));
    let p = &body(&view, a).paragraphs[0];
    assert_eq!(p.text(), "HELLO WORLD");
    assert!(p.runs[0].strike && !p.runs.last().unwrap().strike);
    assert!(!view.change_case(CaseChange::Upper));
    assert!(view.change_case(CaseChange::Lower));
    assert_eq!(body(&view, a).paragraphs[0].text(), "hello world");
    assert!(view.undo());
    assert_eq!(body(&view, a).paragraphs[0].text(), "HELLO WORLD");
}

#[test]
fn text_box_options_are_set_queried_and_undone() {
    let (mut view, a) = three_lines();
    assert!(view.can_set_text_box());
    assert!(view.set_autofit(AutoFit::Grow));
    assert!(!view.set_autofit(AutoFit::Grow));
    assert!(view.set_insets(10_000, 20_000, 30_000, 40_000));
    assert!(view.set_wrap(false));
    assert!(view.set_columns(2, 100_000));
    let options = view.text_box().unwrap();
    assert_eq!(options.fit, Some(AutoFit::Grow));
    assert_eq!(options.insets, Some([10_000, 20_000, 30_000, 40_000]));
    assert_eq!(options.wrap, Some(false));
    assert_eq!(options.columns, Some((2, 100_000)));
    // Growing fitted the height to the three lines of text.
    let frame = view.presentation().slides[view.current()].shapes[a].frame;
    assert!(frame.height > 0);
    // Insets are limited; columns too.
    assert!(view.set_insets(-5, 0, 0, 0));
    assert_eq!(view.text_box().unwrap().insets.unwrap()[0], 0);
    assert!(view.set_columns(100, 0));
    assert_eq!(view.text_box().unwrap().columns.unwrap().0, 16);
    assert!(view.undo());
    assert!(view.undo());
    assert_eq!(
        view.text_box().unwrap().insets,
        Some([10_000, 20_000, 30_000, 40_000])
    );
}

#[test]
fn a_growing_box_follows_its_text_at_four_pixels_a_point() {
    let mut view = blank_slide();
    let a = push(&mut view, text_box(500_000, 500_000, "one"));
    view.select_shape(a);
    assert!(view.set_autofit(AutoFit::Grow));
    let one = view.presentation().slides[view.current()].shapes[a]
        .frame
        .height;
    view.selection = Selection::Text {
        shape: a,
        cell: None,
        anchor: TextPos::new(0, 3),
        caret: TextPos::new(0, 3),
    };
    for line in ["two", "three", "four"] {
        assert!(view.enter(false));
        assert!(view.type_text(line));
    }
    let four = view.presentation().slides[view.current()].shapes[a]
        .frame
        .height;
    // Four lines are about four times as high as one (the insets stay).
    let insets = {
        let b = body(&view, a);
        b.insets[1] + b.insets[3]
    };
    let ratio = (four - insets) as f64 / (one - insets) as f64;
    assert!((3.5..4.5).contains(&ratio), "{ratio}");
}

#[test]
fn a_look_is_copied_from_text_and_from_a_shape_and_pasted() {
    let mut view = blank_slide();
    let a = push(&mut view, text_box(500_000, 500_000, "source"));
    let b = push(&mut view, text_box(500_000, 2_500_000, "target"));
    view.select_shape(a);
    assert!(view.set_strike(Strike::Single));
    assert!(view.set_highlight(Some([9, 9, 9, 255])));
    assert!(view.set_bullet(BulletChoice::Char {
        text: "-".into(),
        font: None
    }));
    assert!(view.set_autofit(AutoFit::Shrink));
    assert!(view.can_copy_look());
    let look: Look = view.copy_look().unwrap();
    assert!(look.character.as_ref().unwrap().strike);
    view.select_shape(b);
    assert!(view.can_paste_look());
    let depth = view.depth();
    assert!(view.paste_look(&look));
    assert_eq!(view.depth(), depth + 1);
    let target = body(&view, b);
    assert!(target.paragraphs[0].runs[0].strike);
    assert_eq!(target.paragraphs[0].runs[0].highlight, Some([9, 9, 9, 255]));
    assert_eq!(target.paragraphs[0].list, Some(List::Char("-".into())));
    assert_eq!(target.fit(), AutoFit::Shrink);
    assert_eq!(target.plain_text(), "target");
    // Pasting the same look again changes nothing.
    assert!(!view.paste_look(&look));
    assert!(view.undo());
    assert!(!body(&view, b).paragraphs[0].runs[0].strike);
}

#[test]
fn the_position_of_a_match_follows_the_search() {
    let mut view = blank_slide();
    push(&mut view, text_box(500_000, 500_000, "needle one"));
    push(&mut view, text_box(500_000, 2_500_000, "needle two"));
    let options = FindOptions::default();
    assert_eq!(view.match_position("needle", options), None);
    view.select_shapes(&[]);
    view.find("needle", options, true).unwrap();
    assert_eq!(view.match_position("needle", options), Some((1, 2)));
    view.find("needle", options, true).unwrap();
    assert_eq!(view.match_position("needle", options), Some((2, 2)));
    assert_eq!(view.match_position("absent", options), None);
    // An edit is noticed: the cache is not stale.
    assert_eq!(view.replace_all("needle", "pin", options), 2);
    assert_eq!(view.match_position("needle", options), None);
}

#[test]
fn every_new_command_commits_a_composition_first() {
    type Command = Box<dyn Fn(&mut SlideView) -> bool>;
    let commands: Vec<(&str, Command)> = vec![
        (
            "set_bullet",
            Box::new(|v| {
                v.set_bullet(BulletChoice::Char {
                    text: "-".into(),
                    font: None,
                })
            }),
        ),
        ("set_bullet_color", Box::new(|v| v.set_bullet_color(None))),
        (
            "set_bullet_size",
            Box::new(|v| v.set_bullet_size(BulletSize::Points(20.0))),
        ),
        ("set_indent", Box::new(|v| v.set_indent(400_000, -200_000))),
        ("set_strike", Box::new(|v| v.set_strike(Strike::Single))),
        (
            "set_underline_kind",
            Box::new(|v| v.set_underline_kind(Some(UnderlineKind::Double))),
        ),
        ("set_char_spacing", Box::new(|v| v.set_char_spacing(2.0))),
        ("set_highlight", Box::new(|v| v.set_highlight(None))),
        ("set_caps", Box::new(|v| v.set_caps(Caps::All))),
        (
            "change_case",
            Box::new(|v| v.change_case(CaseChange::Upper)),
        ),
        ("clear_formatting", Box::new(|v| v.clear_formatting())),
        ("set_autofit", Box::new(|v| v.set_autofit(AutoFit::Shrink))),
        ("set_insets", Box::new(|v| v.set_insets(1, 2, 3, 4))),
        ("set_wrap", Box::new(|v| v.set_wrap(false))),
        ("set_columns", Box::new(|v| v.set_columns(2, 0))),
        (
            "set_text_direction",
            Box::new(|v| v.set_text_direction(aster_slides::TextDirection::Down)),
        ),
        ("set_columns_rtl", Box::new(|v| v.set_columns_rtl(true))),
        ("paste_look", Box::new(|v| v.paste_look(&Look::default()))),
    ];
    for (name, command) in commands {
        let mut view = blank_slide();
        let a = push(&mut view, text_box(500_000, 500_000, "HELLO"));
        view.select_shape(a);
        assert!(view.begin_typing(), "{name}");
        assert!(
            view.ime(ImeEvent::Preedit {
                text: "ni".into(),
                cursor: Some((2, 2)),
            }),
            "{name}"
        );
        assert!(view.is_composing(), "{name}");
        command(&mut view);
        assert!(!view.is_composing(), "{name}: the composition is committed");
    }
}
