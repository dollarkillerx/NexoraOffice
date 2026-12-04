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

use crate::table::DEFAULT_STYLE_ID;
use crate::{Geometry, Group, Layout, Paragraph, Role, Run, Shape, Slide, Table, TextBody};

pub use crate::text_clip::TextClip;

static NEXT: AtomicU64 = AtomicU64::new(1);

pub(crate) fn next_id() -> u64 {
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
    /// The groups the shapes are in, as they were on the slide (with the
    /// ids the shapes' `group` say); empty when none is. A group is here
    /// when all its shapes are.
    pub groups: Vec<Group>,
}

impl ShapeClip {
    pub fn new(shapes: Vec<Shape>, from_view: u64, from_slide: String, size: (i64, i64)) -> Self {
        Self {
            id: next_id(),
            shapes,
            from_view,
            from_slide,
            size,
            groups: Vec::new(),
        }
    }
}

/// A range of table cells copied: the cells themselves, with their text and
/// looks, as a small table; the window keeps it like a [`ShapeClip`] and
/// gives it back to paste (see `table_cells`).
#[derive(Clone, Debug, PartialEq)]
pub struct CellClip {
    pub id: u64,
    /// The cells of the range, with the widths of their columns and the
    /// heights of their rows, merges inside the range kept. A cell has only
    /// what it sets itself (`own_fill`, `own_borders`); what the table style
    /// gave it by its place is not carried.
    pub table: Table,
    /// The range was the whole table: a paste that makes a new table keeps
    /// its style and options.
    pub whole_table: bool,
    /// The cells' text, tab between cells and a line break between rows:
    /// what goes on the system clipboard.
    pub text: String,
    pub from_view: u64,
}

impl CellClip {
    pub fn new(table: Table, whole_table: bool, text: String, from_view: u64) -> Self {
        Self {
            id: next_id(),
            table,
            whole_table,
            text,
            from_view,
        }
    }
}

/// How a copied slide's layout is told in another presentation: its name,
/// its `type`, and what placeholders it has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipLayout {
    pub name: String,
    pub kind: Option<String>,
    pub signature: String,
}

impl ClipLayout {
    pub fn of(layout: &Layout) -> Self {
        Self {
            name: layout.name.clone(),
            kind: layout.kind.clone(),
            signature: layout_signature(layout),
        }
    }
}

/// The placeholder kinds a layout has, in a form that is equal for two
/// layouts that have the same ones (and so, most likely, the same use).
pub fn layout_signature(layout: &Layout) -> String {
    let mut kinds: Vec<String> = layout
        .slide
        .shapes
        .iter()
        .filter(|s| !s.inherited)
        .filter_map(|s| s.placeholder.as_ref())
        .map(|p| p.kind.clone())
        .collect();
    kinds.sort();
    kinds.join(",")
}

/// Slides copied in the strip: everything needed to put them in this
/// presentation (a copy of their parts) or in another (new slides made from
/// what they show, see [`crate::import`]).
#[derive(Clone, Debug, PartialEq)]
pub struct SlideClip {
    pub id: u64,
    /// The slides, in the order of the presentation.
    pub slides: Vec<Slide>,
    pub from_view: u64,
    /// The layout each slide is on, in the presentation it came from.
    pub layouts: Vec<Option<ClipLayout>>,
    /// The slide size of that presentation, EMU.
    pub size: (i64, i64),
}

impl SlideClip {
    pub fn new(
        slides: Vec<Slide>,
        from_view: u64,
        layouts: Vec<Option<ClipLayout>>,
        size: (i64, i64),
    ) -> Self {
        Self {
            id: next_id(),
            slides,
            from_view,
            layouts,
            size,
        }
    }
}

/// What pasting slides did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SlidePaste {
    /// Slides put in the presentation.
    pub pasted: usize,
    /// Shapes of those slides that could not be written in another
    /// presentation (charts, diagrams, other graphics) and were left out.
    pub left_out: usize,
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
/// not come from: text boxes and autoshapes (a preset with its adjust
/// values, or a custom outline), lines, pictures and tables, with their
/// fill, outline, turn, flips and text body properties. Charts, diagrams and
/// other graphics cannot, and neither can an outline that is a preset the
/// reader did not name (`Other("custom")`, a custom outline built from
/// guide names, which is drawn as its frame).
pub fn can_write_as_new(shape: &Shape) -> bool {
    if shape.inherited {
        return false;
    }
    let outline = match &shape.geometry {
        Geometry::Other(name) => {
            name != "custom" && !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric())
        }
        _ => true,
    };
    match shape.role {
        Role::Chart | Role::Graphic => false,
        Role::Table => shape.table.is_some(),
        Role::Picture => shape.picture.is_some() && outline,
        Role::Title | Role::Body | Role::Footer | Role::Shape => outline,
    }
}

/// `shape` as a new shape of another presentation: no source, no
/// placeholder (it is a text box or an autoshape with the look it had),
/// text without the paragraph and run sources, so that the saver writes
/// every look the text has and the new place does not inherit. A table
/// becomes a table made here (see [`table_as_new`]).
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
    if let Some(table) = out.table.as_mut() {
        *table = table_as_new(table);
    }
    out
}

/// A table as one made here, for a presentation it was not copied from. A
/// table in the built-in style PowerPoint starts with keeps the style (its
/// look then follows the target's theme, as a paste in PowerPoint with the
/// destination theme does); any other style may not exist there, so what it
/// gave (fills, edges, the text look) is made explicit in the cells and the
/// style left out. Either way no cell, row or column remembers the file it
/// was read from.
pub fn table_as_new(table: &Table) -> Table {
    let mut out = table.clone();
    out.source = None;
    out.column_origin = vec![None; out.columns.len()];
    let keeps_style = table.style_id.as_deref() == Some(DEFAULT_STYLE_ID) && table.style.is_some();
    if !keeps_style {
        out.style = None;
        out.style_id = None;
        out.flags = Default::default();
    }
    for row in &mut out.rows {
        row.origin = None;
        for cell in &mut row.cells {
            cell.origin = None;
            if !keeps_style {
                cell.own_fill = Some(cell.fill.clone());
                cell.own_borders = [true; 4];
            }
            if let Some(body) = cell.text.as_mut() {
                *body = plain_body(body);
            }
        }
    }
    out
}

pub(crate) fn plain_body(body: &TextBody) -> TextBody {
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
