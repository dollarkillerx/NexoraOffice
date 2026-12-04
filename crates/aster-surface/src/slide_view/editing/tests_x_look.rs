//! Seam of the look that is copied and pasted (B's fills and shadows, V's
//! columns and directions) with pictures (I) and glued connectors (S): a
//! look carries the fill, outline, shadow and the box options of the shape
//! it comes from, and never glue or a crop.

use aster_slides::{Fill, Gradient, GradientPath, Recolour, ShadowPreset, TextDirection};

use super::tests_picture::{deck_view, png_of};
use super::*;
use crate::slide_view::SlideView;

fn typed_box(view: &mut SlideView, text: &str) -> usize {
    assert!(view.insert_shape(NewShape::TextBox));
    assert!(view.type_text(text));
    view.escape();
    view.selection().shape().unwrap()
}

#[test]
fn a_look_carries_fill_shadow_columns_and_direction_and_not_crop_or_glue() {
    let mut view = deck_view();
    assert!(view.add_slide(4));
    // The shape the look comes from.
    let source = typed_box(&mut view, "one two three four five six");
    let mut gradient = Gradient::linear(
        vec![(0.0, [255, 255, 255, 255]), (1.0, [0, 0, 255, 255])],
        0.0,
    );
    gradient.path = Some(GradientPath::Circle);
    assert!(view.set_fill_gradient(&gradient));
    assert!(view.set_shadow_preset(ShadowPreset::BottomRight));
    assert!(view.set_columns(3, 150_000));
    assert!(view.set_text_direction(TextDirection::EastAsian));
    assert!(view.set_columns_rtl(true));
    let look = view.copy_look().expect("a look");
    // A text box to give it to.
    let target = typed_box(&mut view, "plain");
    view.select_shape(target);
    assert!(view.paste_look(&look));
    // A picture with a crop and a colour, and a connector glued at both
    // ends.
    assert!(view.insert_picture(png_of(40, 20, [255, 0, 0, 255], None), (40, 20)));
    let picture = view.selection().shape().unwrap();
    assert!(view.set_picture_crop([0.1, 0.1, 0.1, 0.1]));
    assert!(view.set_picture_recolour(Recolour::Grayscale));
    let line = {
        assert!(view.insert_shape(NewShape::Line));
        view.selection().shape().unwrap()
    };
    let index = view.current();
    {
        let slide = &mut std::sync::Arc::make_mut(&mut view.presentation).slides[index];
        slide.assign_uids();
        assert!(slide.connect(line, 0, Some((source, 3))));
        assert!(slide.connect(line, 1, Some((target, 1))));
    }
    view.forget(None);
    let glue = view.presentation().slides[index].shapes[line].connections;
    let crop_before = view.presentation().slides[index].shapes[picture]
        .picture
        .clone();
    // The look on the picture and on the connector.
    view.selection = Selection::of(vec![picture, line]);
    let _ = view.paste_look(&look);
    let slide = &view.presentation().slides[index];
    assert_eq!(slide.shapes[line].connections, glue, "the glue stays");
    let now = slide.shapes[picture].picture.as_ref().expect("a picture");
    let was = crop_before.as_ref().unwrap();
    assert_eq!(now.crop, was.crop, "the crop stays");
    assert_eq!(now.look, was.look, "the colours stay");
    // The box got the options of the source.
    let body = slide.shapes[target].text.as_ref().unwrap();
    assert_eq!(body.columns, 3);
    assert_eq!(body.column_spacing, 150_000);
    assert!(body.column_rtl);
    assert_eq!(body.direction, TextDirection::EastAsian);
    assert!(matches!(slide.shapes[target].fill, Some(Fill::Gradient(_))));
    assert_eq!(slide.shapes[target].shadow, slide.shapes[source].shadow);
    // Saved and read back, the same.
    let saved = aster_ooxml::pptx_save::save(
        aster_ooxml::pptx_save::blank::presentation(&[
            "Title Slide",
            "Title and Content",
            "Section Header",
            "Title Only",
            "Blank",
        ]),
        view.presentation(),
    )
    .unwrap();
    let read = aster_ooxml::pptx::read(saved).unwrap();
    let got = read.slides[index]
        .shapes
        .iter()
        .filter(|s| s.text.as_ref().is_some_and(|t| t.columns == 3))
        .count();
    assert_eq!(got, 2, "both boxes read back in three columns");
}

fn boxes(view: &SlideView) -> usize {
    view.presentation().slides[view.current()]
        .shapes
        .iter()
        .filter(|s| !s.inherited)
        .count()
}

#[test]
fn a_new_text_box_given_a_direction_or_columns_before_typing_stays_when_left() {
    // A direction or a number of columns is something done to the box (it
    // is a step of the history): the empty box is not taken away.
    for direction in [true, false] {
        let mut view = deck_view();
        assert!(view.add_slide(4));
        assert!(view.insert_shape(NewShape::TextBox));
        assert_eq!(boxes(&view), 1);
        if direction {
            assert!(view.set_text_direction(TextDirection::Down));
        } else {
            assert!(view.set_columns(2, 100_000));
        }
        view.escape();
        view.escape();
        assert_eq!(boxes(&view), 1, "kept (direction: {direction})");
    }
    // A box nothing was done to goes, as before.
    let mut view = deck_view();
    assert!(view.add_slide(4));
    assert!(view.insert_shape(NewShape::TextBox));
    view.escape();
    view.escape();
    assert_eq!(boxes(&view), 0);
}

#[test]
fn a_held_format_is_typed_in_vertical_text_and_a_direction_change_drops_it() {
    let mut view = deck_view();
    assert!(view.add_slide(4));
    assert!(view.insert_shape(NewShape::TextBox));
    assert!(view.type_text("one "));
    assert!(view.set_text_direction(TextDirection::EastAsian));
    // Held in a box that runs its lines down.
    assert!(view.format(TextFormat::Bold));
    assert!(view.has_pending_format());
    assert!(view.type_text("two"));
    let shape = view.selection().shape().unwrap();
    let bold = |view: &SlideView| -> String {
        view.presentation().slides[view.current()].shapes[shape]
            .text
            .as_ref()
            .unwrap()
            .paragraphs[0]
            .runs
            .iter()
            .filter(|r| r.bold)
            .map(|r| r.text.as_str())
            .collect()
    };
    assert_eq!(bold(&view), "two");
    // A format held when the direction changes is let go (any edit does).
    assert!(view.type_text(" "));
    assert!(view.format(TextFormat::Italic));
    assert!(view.set_text_direction(TextDirection::Down));
    assert!(!view.has_pending_format());
    assert!(view.type_text("x"));
    let italic: String = view.presentation().slides[view.current()].shapes[shape]
        .text
        .as_ref()
        .unwrap()
        .paragraphs[0]
        .runs
        .iter()
        .filter(|r| r.italic)
        .map(|r| r.text.as_str())
        .collect();
    assert_eq!(italic, "");
}

#[test]
fn replace_all_in_a_turned_cell_makes_the_row_as_long_as_the_new_text_in_one_step() {
    let mut view = deck_view();
    assert!(view.add_slide(4));
    assert!(view.insert_table(1, 2));
    view.render();
    let shape = view.selection().shape().unwrap();
    view.escape();
    let index = view.current();
    {
        let slide = &mut std::sync::Arc::make_mut(&mut view.presentation).slides[index];
        let cell = &mut slide.shapes[shape].table.as_mut().unwrap().rows[0].cells[0];
        cell.direction = aster_slides::CellDirection::Rotate270;
        let body = cell.text.get_or_insert_with(Default::default);
        body.ensure_paragraph();
        body.insert(aster_slides::edit::TextPos::default(), "cat");
    }
    view.forget(None);
    let height = |view: &SlideView| {
        view.presentation().slides[index].shapes[shape]
            .table
            .as_ref()
            .unwrap()
            .rows[0]
            .height
    };
    let text = |view: &SlideView| {
        view.presentation().slides[index].shapes[shape]
            .table
            .as_ref()
            .unwrap()
            .rows[0]
            .cells[0]
            .text
            .as_ref()
            .unwrap()
            .plain_text()
    };
    let before = height(&view);
    assert_eq!(
        view.replace_all(
            "cat",
            "a very long word that the cell has to be as high as",
            Default::default()
        ),
        1
    );
    assert!(height(&view) > before, "{} > {before}", height(&view));
    assert!(text(&view).starts_with("a very long"));
    assert!(view.undo());
    assert_eq!(text(&view), "cat");
    assert_eq!(height(&view), before);
}
