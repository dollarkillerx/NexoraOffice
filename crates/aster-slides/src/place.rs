//! Where things go on a slide that already has things on it: new shapes and
//! pasted ones step aside instead of landing exactly on a shape that is
//! there.
//!
//! The rule is half a centimetre ([`STEP`]) down and to the right while a
//! shape of the slide has its top-left corner at the spot of the corner of
//! one of the new frames. When the next step would take the frames off the
//! slide the stepping starts again once, near the top-left eighth, and then
//! stops: it never loops and the frames never leave the slide.

use crate::{Frame, Slide};

/// One step: half a centimetre, EMU.
pub const STEP: i64 = 180_000;

/// Two corners closer than this (in both directions) are at the same spot.
const SAME: i64 = STEP / 2;

/// How far (right, down; EMU) frames that are to be put on `slide` (their
/// places relative to each other kept) must move so that no shape of the
/// slide (those it inherits from its layout do not count) has its top-left
/// corner where one of them has, as far as the slide of `size` allows. The
/// frames are taken as they are: this does not keep them on the slide when
/// they start off it.
pub fn step_aside(slide: &Slide, frames: &[Frame], size: (i64, i64)) -> (i64, i64) {
    let Some(first) = frames.first() else {
        return (0, 0);
    };
    let (mut left, mut top) = (first.x, first.y);
    let (mut right, mut bottom) = (first.x + first.width, first.y + first.height);
    for f in &frames[1..] {
        left = left.min(f.x);
        top = top.min(f.y);
        right = right.max(f.x + f.width);
        bottom = bottom.max(f.y + f.height);
    }
    let (width, height) = (right - left, bottom - top);
    let taken = |dx: i64, dy: i64| {
        frames.iter().any(|f| {
            slide.shapes.iter().any(|s| {
                !s.inherited
                    && (s.frame.x - (f.x + dx)).abs() < SAME
                    && (s.frame.y - (f.y + dy)).abs() < SAME
            })
        })
    };
    let (w, h) = size;
    let (mut dx, mut dy) = (0_i64, 0_i64);
    let mut wrapped = false;
    // Each step moves to a new spot, so more steps than shapes always find
    // a free one; the bound also keeps a strange slide from looping.
    for _ in 0..slide.shapes.len() + 2 {
        if !taken(dx, dy) {
            break;
        }
        let (mut nx, mut ny) = (dx + STEP, dy + STEP);
        if left + nx + width > w || top + ny + height > h {
            if wrapped {
                break;
            }
            wrapped = true;
            nx = (w / 8).min(w - width).max(0) - left;
            ny = (h / 8).min(h - height).max(0) - top;
        }
        (dx, dy) = (nx, ny);
    }
    (dx, dy)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Geometry, Role, Shape};

    const SIZE: (i64, i64) = (12_192_000, 6_858_000);

    fn slide_with(frames: &[Frame]) -> Slide {
        let mut slide = Slide::default();
        for frame in frames {
            slide
                .shapes
                .push(Shape::new(*frame, Geometry::Rect, Role::Shape));
        }
        slide
    }

    #[test]
    fn a_free_spot_stays_and_a_taken_one_steps() {
        let spot = Frame::new(4_000_000, 2_000_000, 2_000_000, 1_000_000);
        assert_eq!(step_aside(&slide_with(&[]), &[spot], SIZE), (0, 0));
        assert_eq!(
            step_aside(&slide_with(&[spot]), &[spot], SIZE),
            (STEP, STEP)
        );
        assert_eq!(step_aside(&slide_with(&[spot]), &[], SIZE), (0, 0));
    }

    #[test]
    fn any_of_several_frames_taking_a_spot_moves_them_all() {
        let a = Frame::new(1_000_000, 1_000_000, 1_000_000, 500_000);
        let b = Frame::new(5_000_000, 3_000_000, 1_000_000, 500_000);
        // A shape at b's corner: both move, by the same.
        assert_eq!(step_aside(&slide_with(&[b]), &[a, b], SIZE), (STEP, STEP));
        // Two steps when the first lands on another shape.
        let b2 = Frame::new(b.x + STEP, b.y + STEP, 10, 10);
        assert_eq!(
            step_aside(&slide_with(&[b, b2]), &[a, b], SIZE),
            (2 * STEP, 2 * STEP)
        );
    }

    #[test]
    fn inherited_shapes_do_not_count_and_the_slide_is_never_left() {
        let spot = Frame::new(4_000_000, 2_000_000, 2_000_000, 1_000_000);
        let mut slide = slide_with(&[spot]);
        slide.shapes[0].inherited = true;
        assert_eq!(step_aside(&slide, &[spot], SIZE), (0, 0));
        let (w, h) = (2_000_000, 1_000_000);
        let start = Frame::new(5_000_000, 2_800_000, w, h);
        let mut slide = Slide::default();
        for _ in 0..200 {
            let (dx, dy) = step_aside(&slide, &[start], SIZE);
            let frame = Frame::new(start.x + dx, start.y + dy, w, h);
            assert!(frame.x >= 0 && frame.y >= 0);
            assert!(frame.x + w <= SIZE.0 && frame.y + h <= SIZE.1);
            slide
                .shapes
                .push(Shape::new(frame, Geometry::Rect, Role::Shape));
        }
        let big = Frame::new(0, 0, SIZE.0 * 2, SIZE.1 * 2);
        let _ = step_aside(&slide_with(&[big]), &[big], SIZE);
    }
}
