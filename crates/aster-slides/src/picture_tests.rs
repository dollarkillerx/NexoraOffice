use super::*;
use crate::{Geometry, Role};
use std::sync::Arc;

/// Where the pixel at `(u, v)` (shares of the whole picture) is on the
/// slide, EMU, for a picture shape.
fn slide_point(shape: &Shape, u: f64, v: f64) -> (f64, f64) {
    let crop = shape.picture.as_ref().unwrap().crop;
    let frame = shape.frame;
    let sx = frame.width as f64 / (1.0 - crop[0] - crop[2]);
    let sy = frame.height as f64 / (1.0 - crop[1] - crop[3]);
    let (cx, cy) = (
        frame.x as f64 + frame.width as f64 / 2.0,
        frame.y as f64 + frame.height as f64 / 2.0,
    );
    let (dx, dy) = (
        frame.x as f64 + (u - crop[0]) * sx - cx,
        frame.y as f64 + (v - crop[1]) * sy - cy,
    );
    let (ox, oy) = on_slide(dx, dy, shape.rotation, (shape.flip_h, shape.flip_v));
    (cx + ox, cy + oy)
}

fn picture(frame: Frame, rotation: f64, flips: (bool, bool), crop: [f64; 4]) -> Shape {
    let mut shape = Shape::new(frame, Geometry::Rect, Role::Picture);
    shape.rotation = rotation;
    shape.flip_h = flips.0;
    shape.flip_v = flips.1;
    shape.picture = Some(Picture {
        image: Arc::from(&b"x"[..]),
        crop,
        ..Picture::default()
    });
    shape
}

#[test]
fn cropping_keeps_every_pixel_where_it_is_on_the_slide() {
    let cases = [
        (0.0, (false, false)),
        (90.0, (false, false)),
        (30.0, (false, false)),
        (0.0, (true, false)),
        (0.0, (false, true)),
        (45.0, (true, true)),
        (200.0, (true, false)),
    ];
    let starts = [[0.0; 4], [0.1, 0.05, 0.2, 0.0], [-0.1, 0.0, 0.0, -0.2]];
    let goals = [
        [0.25, 0.0, 0.0, 0.0],
        [0.0, 0.3, 0.1, 0.2],
        [0.2, 0.2, 0.2, 0.2],
        [-0.2, -0.1, 0.3, 0.4],
        [0.0; 4],
    ];
    for (rotation, flips) in cases {
        for start in starts {
            for goal in goals {
                let mut shape = picture(
                    Frame::new(1_000_000, 700_000, 3_000_000, 2_000_000),
                    rotation,
                    flips,
                    start,
                );
                let probes = [(0.3, 0.4), (0.5, 0.5), (0.9, 0.95)];
                let before: Vec<_> = probes
                    .iter()
                    .map(|&(u, v)| slide_point(&shape, u, v))
                    .collect();
                let moved = set_crop(&mut shape, goal);
                assert_eq!(moved, start != clamp_crop(goal));
                let after: Vec<_> = probes
                    .iter()
                    .map(|&(u, v)| slide_point(&shape, u, v))
                    .collect();
                for (b, a) in before.iter().zip(&after) {
                    assert!(
                        (b.0 - a.0).abs() < 3.0 && (b.1 - a.1).abs() < 3.0,
                        "rotation {rotation} flips {flips:?} {start:?} -> {goal:?}: {b:?} {a:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_crop_of_a_side_moves_that_edge_only() {
    let mut shape = picture(
        Frame::new(100, 200, 1000, 500),
        0.0,
        (false, false),
        [0.0; 4],
    );
    assert!(set_crop(&mut shape, [0.25, 0.0, 0.0, 0.5]));
    // The left quarter and the lower half are gone; the scale is the same.
    assert_eq!(shape.frame, Frame::new(350, 200, 750, 250));
    assert!(set_crop(&mut shape, [0.0; 4]));
    assert_eq!(shape.frame, Frame::new(100, 200, 1000, 500));
    assert!(!set_crop(&mut shape, [0.0; 4]));
}

#[test]
fn crops_are_brought_into_range() {
    assert_eq!(clamp_crop([f64::NAN, 0.0, 0.0, 0.0]), [0.0; 4]);
    let c = clamp_crop([0.9, 0.0, 0.9, 0.0]);
    assert!(1.0 - c[0] - c[2] >= MIN_VISIBLE - 1e-9);
    assert!(c[0] > 0.0 && c[2] > 0.0);
    let c = clamp_crop([-5.0, 3.0, 0.0, 0.0]);
    assert_eq!(c[0], -MAX_MARGIN);
    assert!(c[1] < 1.0);
    // A margin is not cut back.
    assert_eq!(clamp_crop([-0.5, 0.0, 0.2, 0.0]), [-0.5, 0.0, 0.2, 0.0]);
    // Not a picture: nothing happens.
    let mut plain = Shape::new(Frame::new(0, 0, 10, 10), Geometry::Rect, Role::Shape);
    assert!(!set_crop(&mut plain, [0.1; 4]));
}

#[test]
fn a_crop_to_a_ratio_takes_the_largest_centred_part() {
    let frame = Frame::new(0, 0, 3000, 1500);
    // 2:1 shown, 1:1 wanted: cut a half of the width.
    let c = crop_for_ratio(frame, [0.0; 4], 1.0, 1.0).unwrap();
    assert!((c[0] - 0.25).abs() < 1e-9 && (c[2] - 0.25).abs() < 1e-9);
    assert_eq!((c[1], c[3]), (0.0, 0.0));
    // Wider wanted: cut the height.
    let c = crop_for_ratio(frame, [0.0; 4], 4.0, 1.0).unwrap();
    assert!((c[1] - 0.25).abs() < 1e-9 && (c[3] - 0.25).abs() < 1e-9);
    // On top of a crop: shares of what is visible.
    let c = crop_for_ratio(frame, [0.1, 0.0, 0.1, 0.0], 1.0, 1.0).unwrap();
    assert!((c[0] - (0.1 + 0.8 * 0.25)).abs() < 1e-9);
    assert!(crop_for_ratio(frame, [0.0; 4], 0.0, 1.0).is_none());
    assert!(crop_for_ratio(frame, [0.0; 4], f64::NAN, 1.0).is_none());
    assert!(crop_for_ratio(Frame::new(0, 0, 0, 5), [0.0; 4], 1.0, 1.0).is_none());
    // The result has the ratio, applied through the frame.
    let mut shape = picture(frame, 0.0, (false, false), [0.0; 4]);
    set_crop(
        &mut shape,
        crop_for_ratio(frame, [0.0; 4], 16.0, 9.0).unwrap(),
    );
    let ratio = shape.frame.width as f64 / shape.frame.height as f64;
    assert!((ratio - 16.0 / 9.0).abs() < 0.01, "{ratio}");
}

#[test]
fn fill_and_fit_set_the_crop_for_the_ratios() {
    // A wide picture (2:1) in a square frame.
    let fill = crop_to_fill_or_fit(1.0, 2.0, true).unwrap();
    assert_eq!(fill, [0.25, 0.0, 0.25, 0.0]);
    let fit = crop_to_fill_or_fit(1.0, 2.0, false).unwrap();
    assert_eq!(fit, [0.0, -0.5, 0.0, -0.5]);
    // A tall picture.
    let fill = crop_to_fill_or_fit(1.0, 0.5, true).unwrap();
    assert_eq!(fill, [0.0, 0.25, 0.0, 0.25]);
    let fit = crop_to_fill_or_fit(1.0, 0.5, false).unwrap();
    assert_eq!(fit, [-0.5, 0.0, -0.5, 0.0]);
    // The same ratio: nothing to do.
    assert_eq!(crop_to_fill_or_fit(1.5, 1.5, true).unwrap(), [0.0; 4]);
    assert_eq!(crop_to_fill_or_fit(1.5, 1.5, false).unwrap(), [0.0; 4]);
    assert!(crop_to_fill_or_fit(0.0, 1.0, true).is_none());
    assert!(crop_to_fill_or_fit(1.0, f64::INFINITY, true).is_none());
}

#[test]
fn a_look_is_brought_into_range() {
    let look = PictureLook {
        transparency: 7.0,
        brightness: f32::NAN,
        contrast: -4.0,
        recolour: Recolour::BlackAndWhite(2.0),
        clear: None,
    }
    .clamped();
    assert_eq!(look.transparency, 1.0);
    assert_eq!(look.brightness, 0.0);
    assert_eq!(look.contrast, -1.0);
    assert_eq!(look.recolour, Recolour::BlackAndWhite(1.0));
    assert!(PictureLook::default().is_plain());
    assert!(!look.is_plain());
}

#[test]
fn the_natural_size_follows_the_resolution_and_the_page() {
    let page = (12_192_000, 6_858_000);
    // 96 pixels of 96 dpi are an inch.
    assert_eq!(natural_frame((96, 48), 96.0, page), (914_400, 457_200));
    // 192 dpi halves it.
    assert_eq!(natural_frame((96, 48), 192.0, page), (457_200, 228_600));
    // A large picture is capped to the page.
    let (w, h) = natural_frame((20_000, 10_000), 96.0, page);
    assert!(w <= page.0 && h <= page.1);
    assert!((w as f64 / h as f64 - 2.0).abs() < 0.001);
    // Nonsense resolutions mean 96.
    assert_eq!(natural_frame((96, 48), 0.0, page), (914_400, 457_200));
    assert_eq!(natural_frame((96, 48), f64::NAN, page), (914_400, 457_200));
}
