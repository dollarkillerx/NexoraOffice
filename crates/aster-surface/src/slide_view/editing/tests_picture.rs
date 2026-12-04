//! Tests of the picture commands: cropping by numbers, fill and fit,
//! replacing, resetting, the natural size, colours, inserting at a place,
//! the ratio lock, and how adjusted and margined pictures are drawn.

use std::sync::Arc;

use aster_slides::{Outline, Recolour, Shape};

use super::{Cursor, Selection, SlideView};
use crate::slide_view::editing::PictureError;

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

/// A PNG of `width` by `height` pixels, every pixel `rgba`; with
/// `dots_per_metre` it says its resolution.
pub(super) fn png_of(
    width: u32,
    height: u32,
    rgba: [u8; 4],
    dots_per_metre: Option<u32>,
) -> Arc<[u8]> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    if let Some(n) = dots_per_metre {
        encoder.set_pixel_dims(Some(png::PixelDimensions {
            xppu: n,
            yppu: n,
            unit: png::Unit::Meter,
        }));
    }
    let mut writer = encoder.write_header().unwrap();
    let data: Vec<u8> = (0..width * height).flat_map(|_| rgba).collect();
    writer.write_image_data(&data).unwrap();
    writer.finish().unwrap();
    Arc::from(out)
}

pub(super) fn deck_view() -> SlideView {
    let bytes = aster_ooxml::pptx_save::blank::presentation(&NAMES);
    let presentation = aster_ooxml::pptx::read(bytes).unwrap();
    let mut view = SlideView::new(Arc::new(presentation));
    view.resize(1600, 1000, 1.0);
    view.render();
    view
}

/// A view with a red picture of this many pixels inserted and selected;
/// its shape's index.
pub(super) fn with_picture(width: u32, height: u32) -> (SlideView, usize) {
    let mut view = deck_view();
    let image = png_of(width, height, [0xFF, 0, 0, 0xFF], None);
    assert!(view.insert_picture(image, (width, height)));
    let index = view.selection.shape().unwrap();
    (view, index)
}

pub(super) fn shape(view: &SlideView, index: usize) -> &Shape {
    &view.presentation.slides[view.current].shapes[index]
}

fn pixel_at(view: &mut SlideView, x: i64, y: i64) -> [u8; 4] {
    let (px, py) = view.screen_point(x, y);
    let width = usize::from(view.size().0);
    let data = view.render().data_as_u8_slice();
    let at = (py as usize * width + px as usize) * 4;
    [data[at], data[at + 1], data[at + 2], data[at + 3]]
}

#[test]
fn a_crop_by_numbers_moves_the_frame_with_it_and_is_one_step_of_undo() {
    let (mut view, i) = with_picture(320, 160);
    let first = shape(&view, i).frame;
    assert_eq!((first.width, first.height), (3_048_000, 1_524_000));
    assert!(view.can_edit_picture() && !view.can_reset_crop());
    assert!(view.set_picture_crop([0.25, 0.0, 0.0, 0.5]));
    let frame = shape(&view, i).frame;
    assert_eq!(frame.x, first.x + 762_000);
    assert_eq!(frame.y, first.y);
    assert_eq!((frame.width, frame.height), (2_286_000, 762_000));
    assert_eq!(view.picture_crop(), Some([0.25, 0.0, 0.0, 0.5]));
    assert!(view.can_reset_crop());
    // Undo and redo are one step each.
    assert!(view.undo());
    assert_eq!(shape(&view, i).frame, first);
    assert_eq!(view.picture_crop(), Some([0.0; 4]));
    assert!(view.redo());
    assert_eq!(shape(&view, i).frame, frame);
    assert!(view.reset_crop());
    assert_eq!(shape(&view, i).frame, first);
    assert!(!view.reset_crop());
    // The same crop again changes nothing.
    assert!(view.set_picture_crop([0.1, 0.1, 0.1, 0.1]));
    assert!(!view.set_picture_crop([0.1, 0.1, 0.1, 0.1]));
    // Not a number, or out of range, is brought in.
    assert!(view.set_picture_crop([f64::NAN, 0.0, 5.0, 0.0]));
    let crop = view.picture_crop().unwrap();
    assert!(1.0 - crop[0] - crop[2] >= 0.0099, "{crop:?}");
}

#[test]
fn crop_to_a_ratio_fill_and_fit() {
    let (mut view, i) = with_picture(320, 160);
    assert!(view.crop_to_ratio(1.0, 1.0));
    let frame = shape(&view, i).frame;
    assert_eq!(frame.width, frame.height);
    assert_eq!(frame.height, 1_524_000);
    assert!(!view.crop_to_ratio(0.0, 1.0));
    assert!(view.reset_crop());
    // A square frame round a 2:1 picture: fill cuts the sides, fit adds
    // margins above and below; the frame itself does not change.
    {
        let slide = &mut Arc::make_mut(&mut view.presentation).slides[0];
        slide.shapes[i].frame.width = 1_524_000;
    }
    let frame = shape(&view, i).frame;
    assert!(view.crop_fill());
    assert_eq!(view.picture_crop(), Some([0.25, 0.0, 0.25, 0.0]));
    assert_eq!(shape(&view, i).frame, frame);
    assert!(!view.crop_fill());
    assert!(view.crop_fit());
    assert_eq!(view.picture_crop(), Some([0.0, -0.5, 0.0, -0.5]));
    assert_eq!(shape(&view, i).frame, frame);
    assert!(view.undo() && view.undo());
    assert_eq!(view.picture_crop(), Some([0.0; 4]));
}

#[test]
fn replacing_keeps_the_shape_and_follows_the_new_ratio() {
    let (mut view, i) = with_picture(320, 160);
    {
        let slide = &mut Arc::make_mut(&mut view.presentation).slides[0];
        slide.shapes[i].line = Some(Outline::new([1, 2, 3, 255], 25_400));
        slide.shapes[i].rotation = 20.0;
    }
    assert!(view.set_picture_crop([0.1, 0.0, 0.0, 0.0]));
    let before = shape(&view, i).clone();
    let new = png_of(100, 400, [0, 0xFF, 0, 0xFF], None);
    assert_eq!(view.replace_picture(new.clone(), "new.png"), Ok(()));
    let after = shape(&view, i);
    assert_eq!(after.picture.as_ref().unwrap().image, new);
    assert_eq!(after.picture.as_ref().unwrap().crop, [0.0; 4]);
    assert_eq!(after.frame.width, before.frame.width);
    assert_eq!(after.frame.height, before.frame.width * 4);
    // A turned picture keeps its centre.
    let centre = |f: &aster_slides::Frame| (f.x * 2 + f.width, f.y * 2 + f.height);
    assert_eq!(centre(&after.frame), centre(&before.frame));
    assert_eq!(after.line, before.line);
    assert_eq!(after.rotation, 20.0);
    assert_eq!(after.source, before.source);
    assert!(view.undo());
    assert_eq!(shape(&view, i), &before);
}

#[test]
fn replacing_refuses_what_cannot_be_decoded_with_a_reason() {
    let (mut view, i) = with_picture(32, 16);
    let before = shape(&view, i).clone();
    assert_eq!(
        view.replace_picture(Arc::from(&b"GIF89a......"[..]), "a.gif"),
        Err(PictureError::Unsupported)
    );
    assert_eq!(
        view.replace_picture(Arc::from(&b"II*\0\x08\0\0\0"[..]), "a.tif"),
        Err(PictureError::Unsupported)
    );
    assert_eq!(
        view.replace_picture(Arc::from(&b"not a picture"[..]), "a.txt"),
        Err(PictureError::Unsupported)
    );
    let whole = png_of(40, 40, [1, 2, 3, 255], None);
    let cut: Arc<[u8]> = Arc::from(&whole[..whole.len() - 30]);
    assert_eq!(
        view.replace_picture(cut, "a.png"),
        Err(PictureError::Broken)
    );
    // Nothing changed, and nothing was put in the history.
    assert_eq!(shape(&view, i), &before);
    // Not a picture selected.
    view.selection = Selection::None;
    assert_eq!(
        view.replace_picture(whole, "a.png"),
        Err(PictureError::NotAPicture)
    );
}

#[test]
fn the_bytes_of_a_picture_are_given_as_they_are() {
    let (mut view, i) = with_picture(8, 8);
    let image = shape(&view, i).picture.as_ref().unwrap().image.clone();
    let out = view.picture_bytes().unwrap();
    assert_eq!(out.extension, "png");
    assert!(Arc::ptr_eq(&out.bytes, &image));
    // A kind that is not decoded is given too.
    {
        let slide = &mut Arc::make_mut(&mut view.presentation).slides[0];
        slide.shapes[i].picture.as_mut().unwrap().image = Arc::from(&b"GIF89a-"[..]);
    }
    assert_eq!(view.picture_bytes().unwrap().extension, "gif");
    view.selection = Selection::None;
    assert!(view.picture_bytes().is_none());
}

#[test]
fn colours_are_set_for_every_selected_picture_and_asked_as_common_values() {
    let (mut view, a) = with_picture(32, 16);
    let image = png_of(32, 16, [0, 0, 0xFF, 0xFF], None);
    assert!(view.insert_picture(image, (32, 16)));
    let b = view.selection.shape().unwrap();
    assert!(view.can_set_picture_look());
    assert_eq!(view.picture_transparency(), Some(0.0));
    assert!(view.set_picture_brightness(20.0));
    assert!(!view.set_picture_brightness(20.0));
    assert_eq!(view.picture_brightness().map(|v| v.round()), Some(20.0));
    // The other picture is not touched; asking for both says they differ.
    view.selection = Selection::of(vec![a, b]);
    assert_eq!(view.picture_brightness(), None);
    assert_eq!(view.picture_contrast(), Some(0.0));
    assert!(view.set_picture_contrast(-40.0));
    assert!(view.set_picture_transparency(250.0));
    assert_eq!(view.picture_transparency(), Some(100.0));
    assert!(!view.set_picture_transparency(f64::NAN));
    assert!(view.set_picture_recolour(Recolour::BlackAndWhite(0.4)));
    assert_eq!(view.picture_recolour(), Some(Recolour::BlackAndWhite(0.4)));
    assert!(!view.set_picture_recolour(Recolour::BlackAndWhite(0.4)));
    for index in [a, b] {
        let look = shape(&view, index).picture.as_ref().unwrap().look;
        assert!((look.contrast + 0.4).abs() < 1e-6);
        assert_eq!(look.transparency, 1.0);
    }
    // One step undoes the last command for both.
    assert!(view.undo());
    assert_eq!(view.picture_recolour(), Some(Recolour::None));
    // Reset takes the adjustments off both.
    assert!(view.can_reset_picture());
    assert!(view.reset_picture());
    assert!(!view.can_reset_picture());
    assert!(!view.reset_picture());
    assert!(shape(&view, a).picture.as_ref().unwrap().look.is_plain());
    // A text shape selected: nothing to act on.
    view.selection = Selection::None;
    assert!(!view.can_set_picture_look());
    assert!(!view.set_picture_brightness(5.0));
    assert_eq!(view.picture_brightness(), None);
}

#[test]
fn reset_takes_off_the_crop_and_the_adjustments_in_one_step() {
    let (mut view, i) = with_picture(64, 32);
    let first = shape(&view, i).clone();
    assert!(!view.can_reset_picture());
    view.set_picture_crop([0.2, 0.2, 0.0, 0.0]);
    view.set_picture_brightness(30.0);
    let depth = view.depth();
    assert!(view.can_reset_picture());
    assert!(view.reset_picture());
    assert_eq!(view.depth(), depth + 1);
    assert_eq!(shape(&view, i), &first);
    assert!(view.undo());
    assert_eq!(view.picture_crop(), Some([0.2, 0.2, 0.0, 0.0]));
}

#[test]
fn the_natural_size_follows_the_resolution_of_the_file() {
    let mut view = deck_view();
    // 300 pixels at 300 dots to the inch: one inch.
    let image = png_of(300, 150, [0, 0, 0xFF, 0xFF], Some(11_811));
    assert!(view.insert_picture(image, (300, 150)));
    let i = view.selection.shape().unwrap();
    assert!(view.can_reset_picture_size());
    assert!(view.reset_picture_size());
    let frame = shape(&view, i).frame;
    assert!(
        frame.width.abs_diff(914_400) < 10 && frame.height.abs_diff(457_200) < 10,
        "{frame:?}"
    );
    assert!(!view.reset_picture_size());
    // Without a resolution: 96 to the inch; and only the visible part.
    let image = png_of(192, 96, [0, 0, 0xFF, 0xFF], None);
    assert!(view.insert_picture(image, (192, 96)));
    let j = view.selection.shape().unwrap();
    assert!(view.set_picture_crop([0.5, 0.0, 0.0, 0.0]));
    // It is as big as it is by nature; make it bigger first.
    {
        let slide = &mut Arc::make_mut(&mut view.presentation).slides[0];
        slide.shapes[j].frame.width *= 2;
        slide.shapes[j].frame.height *= 2;
    }
    let centre = {
        let f = shape(&view, j).frame;
        (f.x * 2 + f.width, f.y * 2 + f.height)
    };
    assert!(view.reset_picture_size());
    let frame = shape(&view, j).frame;
    assert_eq!((frame.width, frame.height), (914_400, 914_400));
    assert_eq!(
        (frame.x * 2 + frame.width, frame.y * 2 + frame.height),
        centre
    );
    // A picture we cannot read the size of is refused.
    {
        let slide = &mut Arc::make_mut(&mut view.presentation).slides[0];
        slide.shapes[j].picture.as_mut().unwrap().image = Arc::from(&b"GIF89a-"[..]);
    }
    assert!(!view.can_reset_picture_size());
    assert!(!view.reset_picture_size());
}

#[test]
fn a_picture_is_inserted_where_it_was_dropped() {
    let mut view = deck_view();
    let image = png_of(96, 48, [0, 0xFF, 0, 0xFF], None);
    let (x, y) = view.screen_point(6_000_000, 3_000_000);
    assert!(view.insert_picture_at(image.clone(), (96, 48), x, y));
    let i = view.selection.shape().unwrap();
    let f = shape(&view, i).frame;
    assert_eq!((f.width, f.height), (914_400, 457_200));
    assert!((f.x + f.width / 2 - 6_000_000).abs() < 2_000);
    assert!((f.y + f.height / 2 - 3_000_000).abs() < 2_000);
    // Dropped at the edge: kept on the slide.
    let (x, y) = view.screen_point(-1_000_000, 50_000_000);
    assert!(view.insert_picture_at(image, (96, 48), x, y));
    let f = shape(&view, view.selection.shape().unwrap()).frame;
    let size = view.presentation.size;
    assert!(f.x >= 0 && f.y >= 0 && f.x + f.width <= size.0 && f.y + f.height <= size.1);
    assert!(!view.insert_picture_at(Arc::from(&b"x"[..]), (1, 1), f64::NAN, 0.0));
}

#[test]
fn commands_wait_for_a_composition_and_a_show() {
    let (mut view, _) = with_picture(32, 16);
    view.preedit = Some(("a".to_owned(), None));
    assert!(view.is_composing());
    assert!(!view.can_edit_picture());
    assert!(!view.can_set_picture_look());
    assert!(!view.can_begin_crop());
    view.preedit = None;
    assert!(view.can_edit_picture() && view.can_begin_crop());
    view.start_show();
    assert!(!view.can_edit_picture() && !view.can_set_picture_look());
    assert!(!view.set_picture_crop([0.1, 0.0, 0.0, 0.0]));
    assert!(!view.set_picture_brightness(10.0));
    assert!(!view.begin_crop());
}

/// Drag the handle at (`fx`, `fy`) of the shape by (`dx`, `dy`) pixels.
fn resize_by(view: &mut SlideView, index: usize, at: (f64, f64), by: (f64, f64), shift: bool) {
    let (rect, _) = view.placed(shape(view, index));
    let (x, y) = (
        rect.x0 + rect.width() * at.0,
        rect.y0 + rect.height() * at.1,
    );
    assert!(matches!(
        view.cursor_at(x, y),
        Cursor::ResizeDown | Cursor::ResizeUp | Cursor::ResizeX | Cursor::ResizeY
    ));
    view.press(x, y, false, 1);
    view.drag(x + by.0, y + by.1, shift);
    view.release();
}

#[test]
fn a_picture_keeps_its_ratio_when_resized_unless_shift_frees_it() {
    let (mut view, i) = with_picture(320, 160);
    let first = shape(&view, i).frame;
    assert!(shape(&view, i).picture.as_ref().unwrap().lock_aspect);
    // A corner: the ratio stays.
    resize_by(&mut view, i, (1.0, 1.0), (80.0, 5.0), false);
    let f = shape(&view, i).frame;
    assert!(f.width > first.width);
    assert!(
        (f.width as f64 / f.height as f64 - 2.0).abs() < 0.01,
        "{f:?}"
    );
    assert!(view.undo());
    // With Shift it is free.
    resize_by(&mut view, i, (1.0, 1.0), (80.0, 5.0), true);
    let f = shape(&view, i).frame;
    assert!(
        (f.width as f64 / f.height as f64 - 2.0).abs() > 0.05,
        "{f:?}"
    );
    assert!(view.undo());
    // An edge: the other side follows, about the middle.
    resize_by(&mut view, i, (1.0, 0.5), (60.0, 0.0), false);
    let f = shape(&view, i).frame;
    assert!(
        (f.width as f64 / f.height as f64 - 2.0).abs() < 0.01,
        "{f:?}"
    );
    assert_eq!(f.y * 2 + f.height, first.y * 2 + first.height);
    assert!(view.undo());
    // A picture without the lock behaves as other shapes: free, and Shift
    // keeps the ratio.
    {
        let slide = &mut Arc::make_mut(&mut view.presentation).slides[0];
        slide.shapes[i].picture.as_mut().unwrap().lock_aspect = false;
    }
    resize_by(&mut view, i, (1.0, 1.0), (80.0, 5.0), false);
    let f = shape(&view, i).frame;
    assert!((f.width as f64 / f.height as f64 - 2.0).abs() > 0.05);
    assert!(view.undo());
    resize_by(&mut view, i, (1.0, 1.0), (80.0, 5.0), true);
    let f = shape(&view, i).frame;
    assert!((f.width as f64 / f.height as f64 - 2.0).abs() < 0.01);
}

#[test]
fn adjusted_pictures_are_drawn_adjusted() {
    let (mut view, i) = with_picture(320, 160);
    let (cx, cy) = {
        let f = shape(&view, i).frame;
        (f.x + f.width / 2, f.y + f.height / 2)
    };
    assert_eq!(pixel_at(&mut view, cx, cy), [0xFF, 0, 0, 0xFF]);
    // Grey: the luminance of red.
    assert!(view.set_picture_recolour(Recolour::Grayscale));
    let p = pixel_at(&mut view, cx, cy);
    assert!(
        p[0] == p[1] && p[1] == p[2] && (70..=80).contains(&p[0]),
        "{p:?}"
    );
    // Brightness lifts the dark channels.
    assert!(view.set_picture_recolour(Recolour::None));
    assert!(view.set_picture_brightness(20.0));
    let p = pixel_at(&mut view, cx, cy);
    assert!(p[0] == 0xFF && (45..=57).contains(&p[1]), "{p:?}");
    // Fully see-through: the page shows.
    assert!(view.set_picture_brightness(0.0));
    assert!(view.set_picture_transparency(100.0));
    let p = pixel_at(&mut view, cx, cy);
    assert!(p[0] > 0xE0 && p[1] > 0xE0 && p[2] > 0xE0, "{p:?}");
    // Half: a mix of red and the page.
    assert!(view.set_picture_transparency(50.0));
    let p = pixel_at(&mut view, cx, cy);
    assert!(p[0] > 0xE0 && (100..160).contains(&p[1]), "{p:?}");
    // The colour made transparent.
    assert!(view.set_picture_transparency(0.0));
    {
        let slide = &mut Arc::make_mut(&mut view.presentation).slides[0];
        slide.shapes[i].picture.as_mut().unwrap().look.clear = Some([0xFF, 0, 0, 0xFF]);
        view.forget(None);
    }
    let p = pixel_at(&mut view, cx, cy);
    assert!(p[1] > 0xE0, "{p:?}");
}

#[test]
fn a_margin_is_not_painted_with_the_edge_of_the_picture() {
    let (mut view, i) = with_picture(320, 160);
    let first = shape(&view, i).frame;
    // A margin as wide as half the picture on the left: the frame grows to
    // the left, the picture stays where it was.
    assert!(view.set_picture_crop([-0.5, 0.0, 0.0, 0.0]));
    let f = shape(&view, i).frame;
    assert_eq!(f.x + f.width, first.x + first.width);
    assert!(f.x < first.x);
    let y = first.y + first.height / 2;
    let margin = pixel_at(&mut view, first.x - first.width / 4, y);
    assert!(margin[1] > 0xE0, "the margin shows the page: {margin:?}");
    assert_eq!(
        pixel_at(&mut view, first.x + first.width / 2, y),
        [0xFF, 0, 0, 0xFF]
    );
}

#[test]
fn a_picture_with_a_look_is_exported() {
    let (mut view, _) = with_picture(8, 4);
    assert!(view.set_picture_recolour(Recolour::Grayscale));
    assert!(view.set_picture_transparency(30.0));
    let pdf = |view: &SlideView| {
        crate::slide_export::export_slides_pdf(
            view.presentation(),
            &crate::slide_export::SlidesPdfOptions::default(),
            &mut |_, _| true,
        )
        .unwrap()
    };
    let (other, _) = with_picture(8, 4);
    let plain = pdf(&other);
    let adjusted = pdf(&view);
    assert!(adjusted.starts_with(b"%PDF"));
    assert!(plain.starts_with(b"%PDF"));
    assert_ne!(plain, adjusted);
}
