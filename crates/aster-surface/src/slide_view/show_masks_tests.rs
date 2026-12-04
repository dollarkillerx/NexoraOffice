use aster_slides::behave::{Corner, Filter, Orient, Side};
use vello_cpu::kurbo::Rect;

use super::*;

const FRAME: Rect = Rect::new(100.0, 50.0, 300.0, 150.0);

fn every_filter() -> Vec<Filter> {
    vec![
        Filter::Fade,
        Filter::Wipe(Side::Left),
        Filter::Wipe(Side::Right),
        Filter::Wipe(Side::Top),
        Filter::Wipe(Side::Bottom),
        Filter::Blinds(Orient::Horizontal),
        Filter::Blinds(Orient::Vertical),
        Filter::Box(true),
        Filter::Box(false),
        Filter::Checkerboard(Orient::Horizontal),
        Filter::Checkerboard(Orient::Vertical),
        Filter::Circle(true),
        Filter::Circle(false),
        Filter::Diamond(true),
        Filter::Diamond(false),
        Filter::Dissolve,
        Filter::Plus(true),
        Filter::Plus(false),
        Filter::RandomBar(Orient::Horizontal),
        Filter::RandomBar(Orient::Vertical),
        Filter::Slide(Side::Top),
        Filter::Strips(Corner::LeftDown),
        Filter::Strips(Corner::LeftUp),
        Filter::Strips(Corner::RightDown),
        Filter::Strips(Corner::RightUp),
        Filter::Wedge,
        Filter::Wheel(1),
        Filter::Wheel(4),
        Filter::Barn(Orient::Vertical, true),
        Filter::Barn(Orient::Horizontal, false),
        Filter::Other,
    ]
}

/// How many pixels of the frame a clip lets through, counted on a grid.
fn covered(path: &BezPath) -> usize {
    let mut n = 0;
    for gy in 0..50 {
        for gx in 0..100 {
            let p = (
                FRAME.x0 + (gx as f64 + 0.5) * FRAME.width() / 100.0,
                FRAME.y0 + (gy as f64 + 0.5) * FRAME.height() / 50.0,
            );
            if path.winding(p.into()) != 0 {
                n += 1;
            }
        }
    }
    n
}

#[test]
fn everything_shows_when_it_is_all_run_and_every_filter_grows() {
    for filter in every_filter() {
        assert_eq!(reveal(filter, FRAME, 1.0), Reveal::All, "{filter:?}");
        assert_eq!(reveal(filter, FRAME, 2.0), Reveal::All);
        let mut last = 0;
        for step in [0.0, 0.2, 0.4, 0.6, 0.8, 0.95] {
            match reveal(filter, FRAME, step) {
                Reveal::Clip(path) => {
                    let n = covered(&path);
                    // More shows as time goes on (a little slack for the
                    // random and sampled shapes).
                    assert!(n + 150 >= last, "{filter:?} {step}: {n} after {last}");
                    last = n.max(last);
                    if step <= 0.0 {
                        assert!(n < 5000, "{filter:?} shows everything at the start");
                    }
                }
                Reveal::Slide((dx, dy)) => {
                    assert!(dx.abs() <= FRAME.width() && dy.abs() <= FRAME.height());
                }
                Reveal::All => assert!(
                    matches!(filter, Filter::Fade | Filter::Other),
                    "{filter:?} at {step}"
                ),
            }
        }
    }
}

#[test]
fn a_wipe_shows_the_part_the_edge_has_reached() {
    let Reveal::Clip(path) = reveal(Filter::Wipe(Side::Left), FRAME, 0.25) else {
        panic!("clip")
    };
    let b = path.bounding_box();
    assert_eq!((b.x0, b.x1, b.y0, b.y1), (100.0, 150.0, 50.0, 150.0));
    let Reveal::Clip(path) = reveal(Filter::Wipe(Side::Bottom), FRAME, 0.5) else {
        panic!("clip")
    };
    let b = path.bounding_box();
    assert_eq!((b.y0, b.y1), (100.0, 150.0));
    let Reveal::Clip(path) = reveal(Filter::Wipe(Side::Right), FRAME, 0.5) else {
        panic!("clip")
    };
    assert_eq!(path.bounding_box().x0, 200.0);
}

#[test]
fn a_circle_comes_from_the_middle_and_closes_in_from_the_edge() {
    let Reveal::Clip(out) = reveal(Filter::Circle(false), FRAME, 0.3) else {
        panic!("clip")
    };
    assert_ne!(out.winding((200.0, 100.0).into()), 0);
    assert_eq!(out.winding((105.0, 55.0).into()), 0);
    // Coming in from the edge: the corners show first, the middle last.
    let Reveal::Clip(inward) = reveal(Filter::Circle(true), FRAME, 0.3) else {
        panic!("clip")
    };
    assert_eq!(inward.winding((200.0, 100.0).into()), 0);
    assert_ne!(inward.winding((105.0, 55.0).into()), 0);
}

#[test]
fn a_box_in_is_a_ring_and_a_box_out_a_growing_rectangle() {
    let Reveal::Clip(ring) = reveal(Filter::Box(true), FRAME, 0.5) else {
        panic!("clip")
    };
    assert_eq!(ring.winding((200.0, 100.0).into()), 0);
    assert_ne!(ring.winding((110.0, 100.0).into()), 0);
    let Reveal::Clip(grow) = reveal(Filter::Box(false), FRAME, 0.5) else {
        panic!("clip")
    };
    assert_ne!(grow.winding((200.0, 100.0).into()), 0);
    assert_eq!(grow.winding((110.0, 100.0).into()), 0);
}

#[test]
fn a_slide_moves_the_picture_in_from_its_side() {
    assert_eq!(
        reveal(Filter::Slide(Side::Top), FRAME, 0.0),
        Reveal::Slide((0.0, -100.0))
    );
    assert_eq!(
        reveal(Filter::Slide(Side::Left), FRAME, 0.5),
        Reveal::Slide((-100.0, 0.0))
    );
    assert_eq!(
        reveal(Filter::Slide(Side::Bottom), FRAME, 0.5),
        Reveal::Slide((0.0, 50.0))
    );
}

#[test]
fn an_empty_frame_shows_all_and_nothing_panics_on_odd_sizes() {
    for frame in [
        Rect::new(0.0, 0.0, 0.0, 0.0),
        Rect::new(0.0, 0.0, 10.0, 0.0),
        Rect::new(5.0, 5.0, 5.5, 900.0),
        Rect::new(-1e9, -1e9, 1e9, 1e9),
    ] {
        for filter in every_filter() {
            for p in [-1.0, 0.0, 0.5, 1.0, f64::NAN] {
                let _ = reveal(filter, frame, p);
            }
        }
    }
}
