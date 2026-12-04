//! Seam of pictures (I) and picture fills (B): both keep their image in a
//! media part of the package. The same image is stored once; replacing the
//! picture leaves the fill and the other way round; a media part goes when
//! no relationship of any part names it (a picture on another slide, or in
//! a layout, keeps it).

use std::io::Read;
use std::sync::Arc;

use aster_slides::Shape;

use super::tests_picture::{deck_view, png_of};
use super::*;
use crate::slide_view::SlideView;

fn media(bytes: &[u8]) -> Vec<String> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut out: Vec<String> = (0..archive.len())
        .map(|i| archive.by_index(i).unwrap().name().to_owned())
        .filter(|n| n.starts_with("ppt/media/"))
        .collect();
    out.sort();
    out
}

fn part(bytes: &[u8], name: &str) -> Vec<u8> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut out = Vec::new();
    archive
        .by_name(name)
        .unwrap()
        .read_to_end(&mut out)
        .unwrap();
    out
}

fn reopen(bytes: &[u8]) -> SlideView {
    let presentation = aster_ooxml::pptx::read(bytes.to_vec()).unwrap();
    let mut view = SlideView::new(Arc::new(presentation));
    view.resize(1600, 1000, 1.0);
    view.render();
    view
}

fn save(base: &[u8], view: &SlideView) -> Vec<u8> {
    aster_ooxml::pptx_save::save(base.to_vec(), view.presentation()).unwrap()
}

/// The picture and the plain box of slide `n` (the first of each kind).
fn picture_and_box(view: &SlideView, n: usize) -> (usize, usize) {
    let shapes = &view.presentation().slides[n].shapes;
    let is = |s: &Shape| !s.inherited;
    let picture = shapes.iter().position(|s| is(s) && s.picture.is_some());
    let boxed = shapes
        .iter()
        .position(|s| is(s) && s.picture.is_none() && s.fill.is_some());
    (picture.expect("a picture"), boxed.expect("a box"))
}

fn image_of(view: &SlideView, n: usize, shape: usize) -> Arc<[u8]> {
    view.presentation().slides[n].shapes[shape]
        .picture
        .as_ref()
        .unwrap()
        .image
        .clone()
}

/// Slide 1 has a picture and a box filled with the same image; slide 2 has
/// the same image as a picture.
fn first_deck(x: &Arc<[u8]>) -> Vec<u8> {
    let base = aster_ooxml::pptx_save::blank::presentation(&[
        "Title Slide",
        "Title and Content",
        "Section Header",
        "Title Only",
        "Blank",
    ]);
    let mut view = deck_view();
    assert!(view.add_slide(4));
    assert!(view.insert_picture(x.clone(), (8, 8)));
    assert!(view.insert_shape(NewShape::Preset("rect")));
    assert_eq!(view.set_fill_picture(x.clone()), Ok(true));
    assert!(view.add_slide(4));
    assert!(view.insert_picture(x.clone(), (8, 8)));
    save(&base, &view)
}

#[test]
fn one_image_used_as_picture_and_fill_on_two_slides_is_stored_once() {
    let x = png_of(8, 8, [255, 0, 0, 255], None);
    let saved = first_deck(&x);
    assert_eq!(media(&saved).len(), 1, "{:?}", media(&saved));
    // The part is the image as it came.
    assert_eq!(part(&saved, &media(&saved)[0]), x.to_vec());
    // It reads back as the same picture, fill and picture.
    let view = reopen(&saved);
    let (p, b) = picture_and_box(&view, 1);
    assert_eq!(image_of(&view, 1, p), x);
    assert!(view.presentation().slides[1].shapes[b].fill.is_some());
}

#[test]
fn replacing_the_picture_leaves_the_fill_and_the_other_slide_and_the_media_they_use() {
    let x = png_of(8, 8, [255, 0, 0, 255], None);
    let y = png_of(8, 8, [0, 255, 0, 255], None);
    let first = first_deck(&x);
    let mut view = reopen(&first);
    view.go_to(1);
    let (p, _) = picture_and_box(&view, 1);
    view.select_shape(p);
    view.replace_picture(y.clone(), "y.png").unwrap();
    let second = save(&first, &view);
    // X is still the fill's and slide 3's; Y is new.
    assert_eq!(media(&second).len(), 2, "{:?}", media(&second));
    let view = reopen(&second);
    let (p, b) = picture_and_box(&view, 1);
    assert_eq!(image_of(&view, 1, p), y);
    assert!(view.presentation().slides[1].shapes[b].fill.is_some());
    let (p3, _) = {
        let shapes = &view.presentation().slides[2].shapes;
        (shapes.iter().position(|s| s.picture.is_some()).unwrap(), 0)
    };
    assert_eq!(image_of(&view, 2, p3), x);
}

#[test]
fn replacing_the_fill_leaves_the_picture_and_takes_the_media_nobody_names_any_more() {
    let x = png_of(8, 8, [255, 0, 0, 255], None);
    let z = png_of(8, 8, [0, 0, 255, 255], None);
    let first = first_deck(&x);
    let mut view = reopen(&first);
    view.go_to(1);
    let (_, b) = picture_and_box(&view, 1);
    view.select_shape(b);
    assert_eq!(view.set_fill_picture(z.clone()), Ok(true));
    let second = save(&first, &view);
    // X stays for the two pictures, Z is new.
    assert_eq!(media(&second).len(), 2, "{:?}", media(&second));
    // Now the pictures give X up too: replace both with Z.
    let mut view = reopen(&second);
    for n in [1, 2] {
        view.go_to(n);
        let (p, _) = {
            let shapes = &view.presentation().slides[n].shapes;
            (shapes.iter().position(|s| s.picture.is_some()).unwrap(), 0)
        };
        view.select_shape(p);
        view.replace_picture(z.clone(), "z.png").unwrap();
    }
    let third = save(&second, &view);
    assert_eq!(media(&third).len(), 1, "X is gone: {:?}", media(&third));
    assert_eq!(part(&third, &media(&third)[0]), z.to_vec());
}
