//! Outlines of shapes: the preset shapes of DrawingML (`rect`, `ellipse`,
//! `rightArrow`, ...), custom geometry scaled into a frame, dash patterns
//! and arrowheads.
//!
//! The interface has no document types: a shape is a frame size (`w` by
//! `h`, in whatever unit the caller draws in) and a list of paths in the
//! same unit, with the frame's top-left corner at the origin and y growing
//! downwards. Writer uses it now; Slides can use it for its own shapes.
//!
//! Everything is bounded: a custom geometry keeps at most [`MAX_POINTS`]
//! points, and every function returns for any input (no panic on NaN or
//! huge numbers: non-finite coordinates are made zero).

mod arrow;
mod custom;
mod guide;
mod line;
mod preset;

pub use arrow::{Arrow, ArrowKind, ArrowSize, Dash, arrow_head, path_ends};
pub use custom::{CustomPath, arc_to, custom};
pub use guide::{Guides, MAX_GUIDES};
pub use line::{LineCap, LineJoin, arrow_inset, shorten};
pub use preset::{
    AdjustHandle, AdjustSpec, Axis, BASIC_NAMES, FAMILY_NAMES, HandleKind, Site, adjust_handles,
    adjust_specs, connection_sites, has_own_sites, is_connector, is_preset, preset, preset_names,
    text_insets,
};

/// A point: x to the right, y down.
pub type Point = (f64, f64);

/// The most points a custom geometry keeps over all its paths.
pub const MAX_POINTS: usize = 10_000;

/// One step of a path.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cmd {
    Move(Point),
    Line(Point),
    /// Control point, end point.
    Quad(Point, Point),
    /// Two control points, end point.
    Cubic(Point, Point, Point),
    Close,
}

impl Cmd {
    /// The end point of the step, if it has one.
    pub fn end(&self) -> Option<Point> {
        match *self {
            Cmd::Move(p) | Cmd::Line(p) | Cmd::Quad(_, p) | Cmd::Cubic(_, _, p) => Some(p),
            Cmd::Close => None,
        }
    }

    /// The step with every point mapped through `f`.
    pub fn map(&self, f: &mut dyn FnMut(Point) -> Point) -> Cmd {
        match *self {
            Cmd::Move(p) => Cmd::Move(f(p)),
            Cmd::Line(p) => Cmd::Line(f(p)),
            Cmd::Quad(a, p) => Cmd::Quad(f(a), f(p)),
            Cmd::Cubic(a, b, p) => Cmd::Cubic(f(a), f(b), f(p)),
            Cmd::Close => Cmd::Close,
        }
    }
}

/// A path and how it is painted.
#[derive(Clone, Debug, PartialEq)]
pub struct SubPath {
    pub cmds: Vec<Cmd>,
    /// Filled with the shape's fill.
    pub fill: bool,
    /// Stroked with the shape's outline.
    pub stroke: bool,
}

impl SubPath {
    pub(crate) fn new(cmds: Vec<Cmd>) -> Self {
        Self {
            cmds,
            fill: true,
            stroke: true,
        }
    }
}

/// A finite number: NaN and infinities are zero.
pub(crate) fn finite(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn end_points() {
        assert_eq!(Cmd::Close.end(), None);
        assert_eq!(Cmd::Line((1.0, 2.0)).end(), Some((1.0, 2.0)));
    }
}
