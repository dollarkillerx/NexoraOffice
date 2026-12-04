//! Seam of the group's frame (S) with pictures (I) and the pointer (Q): a
//! picture in a group that is cropped, replaced or reset refits the group's
//! frame and leaves the bytes of the other members alone; a snapped move of
//! a member does the same.

use std::io::Read;
use std::sync::Arc;

use aster_slides::Slide;

use super::tests_picture::{deck_view, png_of};
use super::*;
use crate::slide_view::SlideView;

fn blank() -> Vec<u8> {
    aster_ooxml::pptx_save::blank::presentation(&[
        "Title Slide",
        "Title and Content",
        "Section Header",
        "Title Only",
        "Blank",
    ])
}

fn slide_xml(bytes: &[u8], n: usize) -> String {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut out = String::new();
    archive
        .by_name(&format!("ppt/slides/slide{n}.xml"))
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    out
}

fn reopen(bytes: &[u8]) -> SlideView {
    let presentation = aster_ooxml::pptx::read(bytes.to_vec()).unwrap();
    let mut view = SlideView::new(Arc::new(presentation));
    view.resize(1600, 1000, 1.0);
    view.render();
    view.go_to(0);
    view
}

fn slide(view: &SlideView) -> &Slide {
    &view.presentation().slides[view.current()]
}

/// A saved deck whose slide has a picture and a box in one group.
fn grouped() -> Vec<u8> {
    let mut view = deck_view();
    assert!(view.add_slide(4));
    assert!(view.insert_picture(png_of(40, 20, [255, 0, 0, 255], None), (40, 20)));
    let picture = view.selection().shape().unwrap();
    assert!(view.insert_shape(NewShape::Rect));
    let boxed = view.selection().shape().unwrap();
    let index = view.current();
    {
        let slide = &mut Arc::make_mut(&mut view.presentation).slides[index];
        slide.shapes[picture].frame =
            aster_slides::Frame::new(1_000_000, 1_000_000, 2_000_000, 1_000_000);
        slide.shapes[boxed].frame =
            aster_slides::Frame::new(4_000_000, 2_500_000, 1_000_000, 1_000_000);
    }
    view.forget(None);
    view.selection = Selection::of(vec![picture, boxed]);
    assert!(view.group());
    aster_ooxml::pptx_save::save(blank(), view.presentation()).unwrap()
}

/// The group's frame is the union of its members' frames.
fn assert_frame_fits(view: &SlideView) {
    let slide = slide(view);
    let group = &slide.groups[0];
    let members = slide.members(group.id);
    let (mut x0, mut y0, mut x1, mut y1) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
    for &m in &members {
        let f = slide.shapes[m].frame;
        x0 = x0.min(f.x);
        y0 = y0.min(f.y);
        x1 = x1.max(f.x + f.width);
        y1 = y1.max(f.y + f.height);
    }
    let f = group.pose.frame;
    let near = |a: i64, b: i64| (a - b).abs() <= 2;
    assert!(
        near(f.x, x0) && near(f.y, y0) && near(f.x + f.width, x1) && near(f.y + f.height, y1),
        "group {f:?} members {x0} {y0} {x1} {y1}"
    );
}

/// The one `p:sp` of the slide (the box in the group), as it is written.
fn box_element(xml: &str) -> String {
    let all = aster_ooxml::xml_edit::find_all(xml, "sp");
    assert_eq!(all.len(), 1, "one box");
    xml[all[0].start..all[0].end].to_owned()
}

fn picture_in(view: &SlideView) -> usize {
    slide(view)
        .shapes
        .iter()
        .position(|s| s.picture.is_some())
        .unwrap()
}

#[test]
fn cropping_replacing_and_resetting_a_picture_in_a_group_refits_the_frame_and_keeps_the_box_bytes()
{
    let first = grouped();
    let box_before = box_element(&slide_xml(&first, 2));
    let mut view = reopen(&first);
    view.go_to(1);
    assert_eq!(slide(&view).groups.len(), 1);
    assert_frame_fits(&view);
    let p = picture_in(&view);
    // A crop of the left and the right fifth.
    view.select_shape(p);
    assert!(view.set_picture_crop([0.2, 0.0, 0.2, 0.0]));
    assert_frame_fits(&view);
    assert_eq!(slide(&view).groups.len(), 1);
    let second = aster_ooxml::pptx_save::save(first.clone(), view.presentation()).unwrap();
    let xml = slide_xml(&second, 2);
    assert_eq!(
        box_element(&xml),
        box_before,
        "the box was not written again"
    );
    assert!(xml.contains("a:srcRect"), "the crop is in the file");
    let reread = reopen(&second);
    let mut reread = reread;
    reread.go_to(1);
    assert_frame_fits(&reread);
    // The picture is replaced by one of another ratio.
    let mut view = reread;
    let p = picture_in(&view);
    view.select_shape(p);
    view.replace_picture(png_of(10, 40, [0, 0, 255, 255], None), "b.png")
        .unwrap();
    assert_frame_fits(&view);
    let third = aster_ooxml::pptx_save::save(second.clone(), view.presentation()).unwrap();
    assert_eq!(box_element(&slide_xml(&third, 2)), box_before);
    // And reset.
    let mut view = reopen(&third);
    view.go_to(1);
    let p = picture_in(&view);
    view.select_shape(p);
    assert!(view.reset_picture() || !view.can_reset_picture());
    assert_frame_fits(&view);
    let fourth = aster_ooxml::pptx_save::save(third.clone(), view.presentation()).unwrap();
    assert_eq!(box_element(&slide_xml(&fourth, 2)), box_before);
}

#[test]
fn moving_a_member_of_a_group_refits_the_frame_and_keeps_the_others_bytes() {
    let first = grouped();
    let box_before = box_element(&slide_xml(&first, 2));
    let mut view = reopen(&first);
    view.go_to(1);
    let p = picture_in(&view);
    view.select_shape(p);
    // Nudge the picture out of the group's frame to the left.
    assert!(view.nudge(-300_000, 0));
    assert_frame_fits(&view);
    let second = aster_ooxml::pptx_save::save(first, view.presentation()).unwrap();
    assert_eq!(box_element(&slide_xml(&second, 2)), box_before);
    let mut again = reopen(&second);
    again.go_to(1);
    assert_frame_fits(&again);
}
