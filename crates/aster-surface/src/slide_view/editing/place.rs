//! Where a new shape goes when the menu inserts it "at the default place"
//! (the middle of the slide): not on top of one that is there already.
//!
//! A shape, text box, table or picture inserted again and again steps down
//! and to the right by half a centimetre while a shape of the slide has its
//! top-left corner at the spot. When the next step would leave the slide
//! the stepping starts again once, near the top-left quarter, and then
//! stops: it never loops and the frame never leaves the slide. (Paste
//! keeps its own rule: see `clipboard.rs`; it steps only on the slide the
//! copy came from, and puts a copy on another slide at the same place.)

use aster_slides::{Frame, Slide};

/// One step: half a centimetre.
pub(super) const STEP: i64 = 180_000;

/// Two corners closer than this (in both directions) are at the same spot.
const SAME: i64 = STEP / 2;

/// `frame` moved by whole steps until no shape of the slide (inherited
/// ones, the layout's, do not count) has its top-left corner at its
/// top-left corner, as far as the slide of `size` allows.
pub(super) fn free_frame(slide: &Slide, frame: Frame, size: (i64, i64)) -> Frame {
    let taken = |f: &Frame| {
        slide.shapes.iter().any(|s| {
            !s.inherited && (s.frame.x - f.x).abs() < SAME && (s.frame.y - f.y).abs() < SAME
        })
    };
    let (w, h) = size;
    let mut frame = frame;
    let mut wrapped = false;
    // Each step moves to a new spot, so more steps than shapes always find
    // a free one; the bound also keeps a strange slide from looping.
    for _ in 0..slide.shapes.len() + 2 {
        if !taken(&frame) {
            break;
        }
        let mut next = Frame {
            x: frame.x + STEP,
            y: frame.y + STEP,
            ..frame
        };
        if next.x + next.width > w || next.y + next.height > h {
            if wrapped {
                break;
            }
            wrapped = true;
            next.x = (w / 8).min(w - frame.width).max(0);
            next.y = (h / 8).min(h - frame.height).max(0);
        }
        frame = next;
    }
    frame
}

#[cfg(test)]
mod tests {
    use super::*;
    use aster_slides::{Geometry, Role, Shape};

    fn slide_with(frames: &[Frame]) -> Slide {
        let mut slide = Slide::default();
        for frame in frames {
            slide
                .shapes
                .push(Shape::new(*frame, Geometry::Rect, Role::Shape));
        }
        slide
    }

    const SIZE: (i64, i64) = (12_192_000, 6_858_000);

    #[test]
    fn a_free_spot_is_kept_and_a_taken_one_steps() {
        let spot = Frame::new(4_000_000, 2_000_000, 2_000_000, 1_000_000);
        assert_eq!(free_frame(&slide_with(&[]), spot, SIZE), spot);
        let moved = free_frame(&slide_with(&[spot]), spot, SIZE);
        assert_eq!((moved.x, moved.y), (spot.x + STEP, spot.y + STEP));
        assert_eq!((moved.width, moved.height), (spot.width, spot.height));
        // A shape a little off the spot still counts as at it.
        let near = Frame::new(spot.x + 1_000, spot.y - 1_000, 10, 10);
        assert_ne!(free_frame(&slide_with(&[near]), spot, SIZE), spot);
    }

    #[test]
    fn inherited_shapes_do_not_count() {
        let spot = Frame::new(4_000_000, 2_000_000, 2_000_000, 1_000_000);
        let mut slide = slide_with(&[spot]);
        slide.shapes[0].inherited = true;
        assert_eq!(free_frame(&slide, spot, SIZE), spot);
    }

    #[test]
    fn a_slide_full_of_stepped_shapes_ends_on_the_slide() {
        let (w, h) = (2_000_000, 1_000_000);
        let start = Frame::new(5_000_000, 2_800_000, w, h);
        let mut slide = Slide::default();
        for _ in 0..200 {
            let frame = free_frame(&slide, start, SIZE);
            assert!(frame.x >= 0 && frame.y >= 0);
            assert!(frame.x + frame.width <= SIZE.0 && frame.y + frame.height <= SIZE.1);
            slide
                .shapes
                .push(Shape::new(frame, Geometry::Rect, Role::Shape));
        }
        // A shape bigger than the slide does not loop either.
        let big = Frame::new(0, 0, SIZE.0 * 2, SIZE.1 * 2);
        let _ = free_frame(&slide_with(&[big]), big, SIZE);
    }
}
