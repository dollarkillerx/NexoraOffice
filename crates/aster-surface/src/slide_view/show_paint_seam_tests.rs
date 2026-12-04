//! Seam of animation (N, M) and drawing (I, B): a fade plays on what a shape
//! is drawn with (a picture with transparency, a picture fill, a shadow): the
//! opacity of the effect multiplies with the opacity of the drawing, and a
//! shadow fades with its shape.

use std::sync::Arc;

use super::*;
use crate::slide_view::{AddEffect, NewShape};

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

fn png(width: u32, height: u32, rgba: [u8; 4]) -> Arc<[u8]> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    let data: Vec<u8> = (0..width * height).flat_map(|_| rgba).collect();
    writer.write_image_data(&data).unwrap();
    writer.finish().unwrap();
    Arc::from(out)
}

/// An empty slide of the Blank layout.
fn view() -> SlideView {
    let bytes = aster_ooxml::pptx_save::blank::presentation(&NAMES);
    let presentation = aster_ooxml::pptx::read(bytes).unwrap();
    let mut view = SlideView::new(Arc::new(presentation));
    view.resize(800, 450, 1.0);
    view.render();
    assert!(view.add_slide(4));
    view
}

/// The picture of the show `ms` after its first step started.
fn frame(view: &mut SlideView, ms: u64) -> Vec<u8> {
    view.show_tick(1000 + ms);
    view.render().data_as_u8_slice().to_vec()
}

/// The pixels that are not the white of the slide, their bounds.
fn ink(data: &[u8], width: usize) -> Option<(usize, usize, usize, usize)> {
    let mut found: Option<(usize, usize, usize, usize)> = None;
    for (i, px) in data.chunks(4).enumerate() {
        // The slide is white; the window around it is not drawn white.
        if px[0] < 250 || px[1] < 250 || px[2] < 250 {
            let (x, y) = (i % width, i / width);
            found = Some(match found {
                None => (x, y, x, y),
                Some((a, b, c, d)) => (a.min(x), b.min(y), c.max(x), d.max(y)),
            });
        }
    }
    found
}

fn green(data: &[u8], width: usize, x: usize, y: usize) -> f64 {
    f64::from(data[(y * width + x) * 4 + 1])
}

/// How much of what the shape draws at (`x`, `y`) shows half way through a
/// 500 ms fade: the share of the way from the page to the full colour.
fn share_at_half(
    view: &mut SlideView,
    at: impl Fn((usize, usize, usize, usize)) -> (usize, usize),
) -> (f64, f64) {
    let width = usize::from(view.width);
    view.start_show();
    view.show_tick(1000);
    let before = view.render().data_as_u8_slice().to_vec();
    view.show_next();
    let _ = frame(view, 0);
    let half = frame(view, 250);
    let full = frame(view, 5000);
    let bounds = ink(&full, width).expect("the shape is on the slide");
    let (x, y) = at(bounds);
    let page = green(&before, width, x, y);
    let end = green(&full, width, x, y);
    let mid = green(&half, width, x, y);
    assert!(
        (page - end).abs() > 20.0,
        "something is drawn there: {page} {end}"
    );
    ((page - mid) / (page - end), page - end)
}

fn with_effect(view: &mut SlideView) {
    assert_eq!(view.add_effect(&AddEffect::new("fade")), 1);
}

#[test]
fn a_fade_on_a_picture_with_transparency_multiplies_the_two() {
    let mut view = view();
    assert!(view.insert_picture(png(8, 8, [255, 0, 0, 255]), (8, 8)));
    assert!(view.set_picture_transparency(50.0));
    with_effect(&mut view);
    let (share, drawn) = share_at_half(&mut view, |b| ((b.0 + b.2) / 2, (b.1 + b.3) / 2));
    // The picture is half transparent: about 127 of the 255 it could be.
    assert!((100.0..150.0).contains(&drawn), "{drawn}");
    assert!((share - 0.5).abs() < 0.06, "the fade is half way: {share}");
}

#[test]
fn a_fade_on_a_picture_fill_fades_the_fill() {
    let mut view = view();
    assert!(view.insert_shape(NewShape::Rect));
    assert_eq!(view.set_fill_picture(png(8, 8, [255, 0, 0, 255])), Ok(true));
    with_effect(&mut view);
    let (share, drawn) = share_at_half(&mut view, |b| ((b.0 + b.2) / 2, (b.1 + b.3) / 2));
    assert!(drawn > 200.0, "{drawn}");
    assert!((share - 0.5).abs() < 0.06, "{share}");
}

#[test]
fn the_shadow_of_a_shape_fades_with_it() {
    let mut view = view();
    assert!(view.insert_shape(NewShape::Rect));
    assert!(view.set_shadow(Some(aster_slides::Shadow {
        color: [0, 0, 0, 255],
        blur: 0,
        distance: 300_000,
        direction: 45.0,
        rotate_with_shape: false,
    })));
    with_effect(&mut view);
    // A pixel in the shadow: just inside the bottom right of everything
    // that is drawn.
    let (share, drawn) = share_at_half(&mut view, |b| (b.2 - 2, b.3 - 2));
    assert!(drawn > 20.0, "{drawn}");
    assert!(
        (share - 0.5).abs() < 0.08,
        "the shadow is half way too: {share}"
    );
}
