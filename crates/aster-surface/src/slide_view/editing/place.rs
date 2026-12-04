//! Where a new shape goes when the menu inserts it "at the default place"
//! (the middle of the slide): not on top of one that is there already.
//!
//! A shape, text box, table or picture inserted again and again steps down
//! and to the right by half a centimetre while a shape of the slide has its
//! top-left corner at the spot. When the next step would leave the slide
//! the stepping starts again once, near the top-left quarter, and then
//! stops: it never loops and the frame never leaves the slide. (Paste has
//! its own rule: see `clipboard.rs`; on the slide the copy came from it
//! shifts by a quarter inch each time, on another slide it steps aside the
//! same way as here.)

use aster_slides::{Frame, Slide};

/// `frame` moved by whole steps until no shape of the slide (inherited
/// ones, the layout's, do not count) has its top-left corner at its
/// top-left corner, as far as the slide of `size` allows (the rule is
/// [`aster_slides::place::step_aside`], which paste uses for several frames
/// at once).
pub(super) fn free_frame(slide: &Slide, frame: Frame, size: (i64, i64)) -> Frame {
    let (dx, dy) = aster_slides::place::step_aside(slide, &[frame], size);
    Frame {
        x: frame.x + dx,
        y: frame.y + dy,
        ..frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aster_slides::place::STEP;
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
