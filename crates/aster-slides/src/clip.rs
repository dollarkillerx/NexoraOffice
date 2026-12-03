//! Shapes and slides on a clipboard.
//!
//! The view hands out a [`ShapeClip`] when shapes are copied or cut; the
//! window keeps it (its own private clipboard, as Writer does) and gives it
//! back to paste. The clip holds the shapes as they were, with where they
//! came from, so that a paste on the slide they were copied from can be
//! written as a copy of their elements, and a paste anywhere else as new
//! shapes.
//!
//! [`can_write_as_new`] is the one place that says which shapes the saver
//! can write as new elements (`new_shape` in `aster-ooxml`); a shape it
//! rejects is left out of a paste anywhere but on its own slide, and the
//! paste says how many were. Keep it in step with `new_shape`.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::{Geometry, Paragraph, Role, Run, Shape, Slide, TextBody};

static NEXT: AtomicU64 = AtomicU64::new(1);

fn next_id() -> u64 {
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Shapes copied from a slide.
#[derive(Clone, Debug, PartialEq)]
pub struct ShapeClip {
    /// Different for every copy: pasting the same clip again shifts the
    /// shapes further.
    pub id: u64,
    /// The shapes in drawing order, as they were on the slide.
    pub shapes: Vec<Shape>,
    /// The presentation (view) and slide they were copied from, and that
    /// slide's size in EMU.
    pub from_view: u64,
    pub from_slide: String,
    pub size: (i64, i64),
}

impl ShapeClip {
    pub fn new(shapes: Vec<Shape>, from_view: u64, from_slide: String, size: (i64, i64)) -> Self {
        Self {
            id: next_id(),
            shapes,
            from_view,
            from_slide,
            size,
        }
    }
}

/// A slide copied in the strip.
#[derive(Clone, Debug, PartialEq)]
pub struct SlideClip {
    pub id: u64,
    pub slide: Slide,
    pub from_view: u64,
}

impl SlideClip {
    pub fn new(slide: Slide, from_view: u64) -> Self {
        Self {
            id: next_id(),
            slide,
            from_view,
        }
    }
}

/// What a paste did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PasteOutcome {
    /// Shapes put on the slide.
    pub pasted: usize,
    /// Shapes that could not be written in this presentation (charts,
    /// diagrams, other graphics) and were left out.
    pub left_out: usize,
}

/// A name for a slide that stays the same while slides move about: its
/// part for a slide read from the file, its part and place for a copy of
/// one, else its place.
pub fn slide_key(slide: &Slide, index: usize) -> String {
    match slide.source.as_deref() {
        Some(source) if !source.copy => source.part.clone(),
        Some(source) => format!("{}#{index}", source.part),
        None => format!("#{index}"),
    }
}

/// Whether the saver can write `shape` as a new element in a slide it does
/// not come from: text boxes, autoshapes with a preset outline of the kinds
/// it writes, lines and pictures. Charts, diagrams and other graphics
/// cannot, and neither can tables yet, nor shapes with a custom or other
/// preset outline (written as rectangles today).
pub fn can_write_as_new(shape: &Shape) -> bool {
    if shape.inherited {
        return false;
    }
    match shape.role {
        Role::Chart | Role::Graphic | Role::Table => false,
        Role::Picture => shape.picture.is_some(),
        Role::Title | Role::Body | Role::Footer | Role::Shape => {
            !matches!(shape.geometry, Geometry::Other(_))
        }
    }
}

/// `shape` as a new shape of another presentation: no source, no
/// placeholder (it is a text box or an autoshape with the look it had),
/// text without the paragraph and run sources, so that the saver writes
/// every look the text has and the new place does not inherit.
pub fn as_new_shape(shape: &Shape) -> Shape {
    let mut out = shape.clone();
    out.source = None;
    out.inherited = false;
    if out.placeholder.take().is_some()
        || matches!(out.role, Role::Title | Role::Body | Role::Footer)
    {
        out.role = Role::Shape;
    }
    if let Some(body) = out.text.as_mut() {
        *body = plain_body(body);
    }
    out
}

fn plain_body(body: &TextBody) -> TextBody {
    let paragraph = |p: &Paragraph| Paragraph {
        runs: p.runs.iter().map(plain_run).collect(),
        end: plain_run(&p.end),
        source: None,
        ..p.clone()
    };
    TextBody {
        paragraphs: body.paragraphs.iter().map(paragraph).collect(),
        levels: body.levels.as_ref().map(Arc::clone),
        ..body.clone()
    }
}

fn plain_run(run: &Run) -> Run {
    Run {
        source: None,
        ..run.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Frame;

    #[test]
    fn what_the_saver_cannot_write_as_new_is_refused() {
        let frame = Frame::new(0, 0, 10, 10);
        assert!(can_write_as_new(&Shape::new(
            frame,
            Geometry::Rect,
            Role::Shape
        )));
        assert!(can_write_as_new(&Shape::new(
            frame,
            Geometry::Line,
            Role::Shape
        )));
        assert!(!can_write_as_new(&Shape::new(
            frame,
            Geometry::Rect,
            Role::Chart
        )));
        assert!(!can_write_as_new(&Shape::new(
            frame,
            Geometry::Rect,
            Role::Picture
        )));
        let mut inherited = Shape::new(frame, Geometry::Rect, Role::Shape);
        inherited.inherited = true;
        assert!(!can_write_as_new(&inherited));
    }

    #[test]
    fn a_title_becomes_a_plain_shape_without_sources() {
        let mut shape = Shape::new(Frame::new(1, 2, 3, 4), Geometry::Rect, Role::Title);
        shape.placeholder = Some(crate::Placeholder {
            kind: "title".into(),
            idx: None,
        });
        let new = as_new_shape(&shape);
        assert_eq!(new.role, Role::Shape);
        assert!(new.placeholder.is_none() && new.source.is_none());
        assert_eq!(new.frame, shape.frame);
    }
}
