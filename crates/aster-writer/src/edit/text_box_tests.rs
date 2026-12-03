//! Tests of making a text box, wrap sides, cropping and what is refused.

use super::*;
use crate::edit::table_tests::{doc_of, pos};
use crate::{Drawing, DrawingContent, FloatAt, OBJECT, Path, Wrap, WrapText};

fn png() -> Arc<[u8]> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.extend([0; 20]);
    Arc::from(bytes)
}

fn with_picture() -> Document {
    let mut doc = doc_of(&["abcd", "second"]);
    insert_picture(&mut doc, &pos(0, 2), png(), (1_000_000, 500_000), None).unwrap();
    doc
}

fn drawing(doc: &Document, block: usize, offset: usize) -> Drawing {
    drawing_at(doc, &pos(block, offset))
        .expect("a drawing")
        .clone()
}

#[test]
fn a_new_text_box_is_what_the_brief_says() {
    let mut doc = doc_of(&["abcd", "second"]);
    let story = insert_text_box(&mut doc, &pos(0, 2)).expect("a box");
    assert!(story.is_text_box());
    assert_eq!(
        doc.paragraph(&Path::body(0)).unwrap().text(),
        format!("ab{OBJECT}cd")
    );
    let d = drawing(&doc, 0, 2);
    assert_eq!(d.size, (1_800_000, 900_000));
    assert!(!d.vml);
    let float = d.float.unwrap();
    assert_eq!(
        (float.wrap, float.wrap_text),
        (Wrap::Square, WrapText::BothSides)
    );
    assert!(!float.behind);
    assert_eq!(float.x.at, FloatAt::Offset(0));
    let DrawingContent::TextBox(text_box) = &d.content else {
        panic!("a text box");
    };
    assert!(text_box.autofit);
    assert_eq!(text_box.fill, None);
    let line = text_box.line.unwrap();
    assert_eq!((line.width, line.color), (0.75, Some([0, 0, 0, 255])));
    assert_eq!(text_box.blocks.len(), 1);
    assert_eq!(doc.paragraph(&Path::in_story(story, 0)).unwrap().text(), "");
    assert_eq!(
        doc.story_start(story).unwrap().path,
        Path::in_story(story, 0)
    );
    assert_eq!(text_box_story_at(&doc, &pos(0, 2)), Some(story));
    assert_eq!(text_box_story_at(&doc, &pos(0, 0)), None);
    assert!(can_select_text_box(&doc, &pos(0, 2)));
}

#[test]
fn a_text_box_is_made_in_the_body_only_and_not_in_a_table() {
    let mut doc = doc_of(&["abcd"]);
    assert!(can_insert_text_box(&doc, &pos(0, 1)));
    // No paragraph there.
    assert!(!can_insert_text_box(&doc, &pos(5, 0)));
    assert_eq!(insert_text_box(&mut doc, &pos(5, 0)), None);
    // Inside a box: not.
    let story = insert_text_box(&mut doc, &pos(0, 0)).unwrap();
    let inside = Pos::new(Path::in_story(story, 0), 0);
    assert!(!can_insert_text_box(&doc, &inside));
    assert_eq!(insert_text_box(&mut doc, &inside), None);
    assert_eq!(doc.text_box_sites().len(), 1);
}

#[test]
fn boxes_after_a_new_one_keep_reading_order() {
    let mut doc = doc_of(&["abcd", "second"]);
    // Alone, the later box is the first; a box put before it takes its
    // number, and it becomes the second.
    let late = insert_text_box(&mut doc, &pos(1, 3)).unwrap();
    let early = insert_text_box(&mut doc, &pos(0, 1)).unwrap();
    assert_eq!(early, late);
    let sites = doc.text_box_sites();
    assert_eq!(sites.len(), 2);
    assert_eq!(sites[0].host.steps, vec![0]);
    assert_eq!(sites[1].host.steps, vec![1]);
    assert_eq!(text_box_story_at(&doc, &pos(0, 1)), Some(sites[0].id));
}

#[test]
fn a_box_can_be_moved_resized_and_given_other_layouts_like_a_picture() {
    let mut doc = doc_of(&["abcd"]);
    insert_text_box(&mut doc, &pos(0, 2)).unwrap();
    let at = pos(0, 2);
    assert!(move_floating_drawing(&mut doc, &at, (1000, 2000), (0, 0)));
    let float = drawing(&doc, 0, 2).float.unwrap();
    assert_eq!(
        (float.x.at, float.y.at),
        (FloatAt::Offset(1000), FloatAt::Offset(2000))
    );
    // The height of a box that fits stays while only the width changes;
    // another height ends the fitting.
    resize_drawing(&mut doc, &at, (2_000_000, 900_000));
    let d = drawing(&doc, 0, 2);
    assert_eq!(d.size, (2_000_000, 900_000));
    assert!(matches!(&d.content, DrawingContent::TextBox(t) if t.autofit));
    resize_drawing(&mut doc, &at, (2_000_000, 1_500_000));
    let d = drawing(&doc, 0, 2);
    assert_eq!(d.size, (2_000_000, 1_500_000));
    assert!(matches!(&d.content, DrawingContent::TextBox(t) if !t.autofit));
    // Layouts, inline included; the text of the box is kept.
    assert!(set_picture_layout(&mut doc, &at, PictureLayout::BehindText));
    assert!(set_picture_layout(&mut doc, &at, PictureLayout::Inline));
    let d = drawing(&doc, 0, 2);
    assert_eq!(d.float, None);
    assert!(matches!(&d.content, DrawingContent::TextBox(t) if t.blocks.len() == 1));
    assert_eq!(doc.text_box_sites().len(), 1);
}

#[test]
fn a_drawing_read_from_vml_is_not_changed() {
    let mut doc = with_picture();
    super::picture::with_drawing_for_tests(&mut doc, &pos(0, 2), |d| {
        d.vml = true;
        d.float = None;
    });
    let at = pos(0, 2);
    assert!(!drawing_editable(&drawing(&doc, 0, 2)));
    assert!(!set_picture_layout(&mut doc, &at, PictureLayout::Square));
    assert!(!set_picture_crop(&mut doc, &at, [0.1, 0.0, 0.0, 0.0]));
    resize_drawing(&mut doc, &at, (5, 5));
    assert_eq!(drawing(&doc, 0, 2).size, (1_000_000, 500_000));
    assert!(!can_select_text_box(&doc, &at));
}

#[test]
fn the_side_of_the_text_is_set_for_square_and_tight_wraps_only() {
    let mut doc = with_picture();
    let at = pos(0, 2);
    assert_eq!(wrap_side(&drawing(&doc, 0, 2)), None);
    assert!(!set_wrap_side(&mut doc, &at, WrapText::Left));
    set_picture_layout(&mut doc, &at, PictureLayout::Square);
    assert_eq!(wrap_side(&drawing(&doc, 0, 2)), Some(WrapText::BothSides));
    assert!(!set_wrap_side(&mut doc, &at, WrapText::BothSides));
    let before = drawing(&doc, 0, 2);
    assert!(set_wrap_side(&mut doc, &at, WrapText::Left));
    let after = drawing(&doc, 0, 2);
    assert_eq!(wrap_side(&after), Some(WrapText::Left));
    // Only the side changed.
    let mut expected = before;
    expected.float.as_mut().unwrap().wrap_text = WrapText::Left;
    assert_eq!(after, expected);
    set_picture_layout(&mut doc, &at, PictureLayout::Tight);
    assert_eq!(wrap_side(&drawing(&doc, 0, 2)), Some(WrapText::Left));
    assert!(set_wrap_side(&mut doc, &at, WrapText::Largest));
    for layout in [
        PictureLayout::TopAndBottom,
        PictureLayout::BehindText,
        PictureLayout::InFrontOfText,
        PictureLayout::Inline,
    ] {
        set_picture_layout(&mut doc, &at, layout);
        assert_eq!(wrap_side(&drawing(&doc, 0, 2)), None, "{layout:?}");
        assert!(!set_wrap_side(&mut doc, &at, WrapText::Right));
    }
    // A text box has sides too.
    let mut doc = doc_of(&["abcd"]);
    insert_text_box(&mut doc, &pos(0, 0)).unwrap();
    assert!(set_wrap_side(&mut doc, &pos(0, 0), WrapText::Right));
    assert_eq!(wrap_side(&drawing(&doc, 0, 0)), Some(WrapText::Right));
}

#[test]
fn cropping_changes_the_size_so_that_the_scale_stays() {
    let mut doc = with_picture();
    let at = pos(0, 2);
    let crop_of = |doc: &Document| picture_crop(&drawing(doc, 0, 2)).unwrap();
    assert_eq!(crop_of(&doc), [0.0; 4]);
    assert!(set_picture_crop(&mut doc, &at, [0.25, 0.1, 0.25, 0.0]));
    let d = drawing(&doc, 0, 2);
    assert_eq!(crop_of(&doc), [0.25, 0.1, 0.25, 0.0]);
    // Half the width and nine tenths of the height are left.
    assert_eq!(d.size, (500_000, 450_000));
    // Changing the crop again works from what is shown now.
    assert!(set_picture_crop(&mut doc, &at, [0.0, 0.1, 0.0, 0.0]));
    assert_eq!(drawing(&doc, 0, 2).size, (1_000_000, 450_000));
    // The same crop is no change; invalid ones are refused.
    assert!(!set_picture_crop(&mut doc, &at, [0.0, 0.1, 0.0, 0.0]));
    for bad in [
        [0.96, 0.0, 0.0, 0.0],
        [-0.1, 0.0, 0.0, 0.0],
        [0.5, 0.0, 0.5, 0.0],
        [0.0, 0.5, 0.0, 0.46],
        [f64::NAN, 0.0, 0.0, 0.0],
    ] {
        assert!(!set_picture_crop(&mut doc, &at, bad), "{bad:?}");
    }
    assert_eq!(crop_of(&doc), [0.0, 0.1, 0.0, 0.0]);
    // Back to nothing: the whole picture, at the size it first had.
    assert!(set_picture_crop(&mut doc, &at, [0.0; 4]));
    assert_eq!(drawing(&doc, 0, 2).size, (1_000_000, 500_000));
    // Values are held to the grid a file has.
    assert!(set_picture_crop(
        &mut doc,
        &at,
        [0.123_456_789, 0.0, 0.0, 0.0]
    ));
    assert_eq!(crop_of(&doc)[0], 0.12346);
}

#[test]
fn only_pictures_are_cropped() {
    let mut doc = doc_of(&["abcd"]);
    insert_text_box(&mut doc, &pos(0, 0)).unwrap();
    assert!(!set_picture_crop(
        &mut doc,
        &pos(0, 0),
        [0.1, 0.0, 0.0, 0.0]
    ));
    assert_eq!(picture_crop(&drawing(&doc, 0, 0)), None);
}
