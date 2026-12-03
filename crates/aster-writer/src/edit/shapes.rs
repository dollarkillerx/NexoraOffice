//! Shapes as objects: the fill and line of a shape or text box, new
//! shapes, and text in a shape.
//!
//! What a shape, group or chart can be given besides these (a size, a place,
//! a layout, a side for the text) is what any drawing can:
//! [`super::resize_drawing`], [`super::move_floating_drawing`],
//! [`super::set_picture_layout`], [`super::set_wrap_side`]. Taking one away
//! is deleting its object character.
//!
//! **Fill and line.** [`shape_fill`] and [`shape_line`] say what the
//! drawing has (not for groups and charts); [`set_shape_fill`] and
//! [`set_shape_line`] change it. A gradient, pattern or picture fill reads
//! as [`FillState::Other`] until a colour is chosen, which replaces it; a
//! theme colour is replaced by the chosen RGB colour. The saver writes both
//! into `wps:spPr`.
//!
//! **New shapes** ([`insert_shape`]) are floating, in front of the text, 72
//! points square (lines 72 long), filled with the first accent colour of the
//! document's theme ([`crate::Settings::theme_accent1`]) and outlined with a
//! darker shade of it, as Word does.
//!
//! **Text in a shape.** A shape that has text is a text box
//! ([`crate::TextBox::shape`] says how it looks); [`add_shape_text`] makes
//! the text box of one that has none. Text of shapes inside a group is drawn
//! only: it is not a story and cannot be edited.

use std::sync::Arc;

use super::picture::with_drawing;
use super::{drawing_at, drawing_editable, insert_index, snap};
use crate::graphic::{
    Arrow, ArrowKind, ArrowSize, BoxShape, Dash, Geometry, Outline, ShapeLook, Xform,
};
use crate::track::Reviewer;
use crate::{
    Border, BorderStyle, Document, Drawing, DrawingContent, Float, FloatAt, FloatAxis, FloatFrom,
    Graphic, Inline, Paragraph, Pos, Rgba, Run, StoryId, TextBox, Wrap, WrapText,
};

/// The thinnest and the thickest outline, points.
pub const MIN_LINE: f64 = 0.25;
pub const MAX_LINE: f64 = 6.0;

/// A shape that is 72 points a side (lines: long), in EMU.
pub const SHAPE_SIZE: i64 = 914_400;

/// Word's first accent colour when the document has no theme.
const DEFAULT_ACCENT: Rgba = [0x44, 0x72, 0xc4, 0xff];

/// What a shape or text box is filled with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FillState {
    None,
    Solid(Rgba),
    /// A gradient, pattern or picture.
    Other,
}

/// An outline: colour, width in points and how it is dashed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LineStyle {
    pub color: Rgba,
    pub width: f64,
    pub dash: Dash,
}

/// What kind of graphic a drawing is, for the menus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphicKind {
    /// A shape that is not a line.
    Shape,
    /// A straight line or connector.
    Line,
    /// A group, canvas or diagram.
    Group,
    Chart,
}

/// The shapes [`insert_shape`] makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeKind {
    Rectangle,
    RoundedRectangle,
    Ellipse,
    Triangle,
    RightArrow,
    /// A straight line.
    Line,
    /// A straight line with an arrow head at its end.
    Arrow,
}

impl ShapeKind {
    /// The name of the preset geometry.
    pub fn preset(self) -> &'static str {
        match self {
            ShapeKind::Rectangle => "rect",
            ShapeKind::RoundedRectangle => "roundRect",
            ShapeKind::Ellipse => "ellipse",
            ShapeKind::Triangle => "triangle",
            ShapeKind::RightArrow => "rightArrow",
            ShapeKind::Line => "line",
            ShapeKind::Arrow => "straightConnector1",
        }
    }

    fn is_line(self) -> bool {
        matches!(self, ShapeKind::Line | ShapeKind::Arrow)
    }
}

/// What kind of graphic `drawing` is; `None` for pictures, text boxes and
/// what the model does not hold.
pub fn graphic_kind(drawing: &Drawing) -> Option<GraphicKind> {
    match &drawing.content {
        DrawingContent::Graphic(Graphic::Shape(shape)) => Some(if is_line_geometry(&shape.look) {
            GraphicKind::Line
        } else {
            GraphicKind::Shape
        }),
        DrawingContent::Graphic(Graphic::Group { .. }) => Some(GraphicKind::Group),
        DrawingContent::Graphic(Graphic::Chart(_)) => Some(GraphicKind::Chart),
        _ => None,
    }
}

fn is_line_geometry(look: &ShapeLook) -> bool {
    matches!(&look.geometry, Geometry::Preset { name, .. }
        if matches!(name.as_str(), "line" | "straightConnector1"
            | "bentConnector2" | "bentConnector3" | "curvedConnector2" | "curvedConnector3"))
}

/// Whether `drawing` has a fill and a line that can be changed: a shape or
/// a text box that can be edited ([`drawing_editable`]).
pub fn can_style(drawing: &Drawing) -> bool {
    drawing_editable(drawing)
        && matches!(
            &drawing.content,
            DrawingContent::TextBox(_) | DrawingContent::Graphic(Graphic::Shape(_))
        )
}

/// What `drawing` is filled with; `None` where [`can_style`] says no.
pub fn shape_fill(drawing: &Drawing) -> Option<FillState> {
    if !can_style(drawing) {
        return None;
    }
    let of = |shape: &BoxShape| {
        if shape.fill_other {
            FillState::Other
        } else {
            shape.look.fill.map_or(FillState::None, FillState::Solid)
        }
    };
    Some(match &drawing.content {
        DrawingContent::Graphic(Graphic::Shape(shape)) => of(shape),
        DrawingContent::TextBox(text_box) => match &text_box.shape {
            Some(shape) => of(shape),
            None => text_box.fill.map_or(FillState::None, FillState::Solid),
        },
        _ => return None,
    })
}

/// The outline of `drawing`: `Some(None)` for no line, `None` where
/// [`can_style`] says no.
pub fn shape_line(drawing: &Drawing) -> Option<Option<LineStyle>> {
    if !can_style(drawing) {
        return None;
    }
    let of = |outline: &Outline| LineStyle {
        color: outline.color,
        width: outline.width,
        dash: outline.dash,
    };
    Some(match &drawing.content {
        DrawingContent::Graphic(Graphic::Shape(shape)) => shape.look.line.as_ref().map(of),
        DrawingContent::TextBox(text_box) => match &text_box.shape {
            Some(shape) => shape.look.line.as_ref().map(of),
            None => text_box.line.as_ref().map(|border| LineStyle {
                color: border.color.unwrap_or([0, 0, 0, 255]),
                width: f64::from(border.width),
                dash: Dash::Solid,
            }),
        },
        _ => return None,
    })
}

fn rect_shape(fill: Option<Rgba>, line: Option<Outline>) -> BoxShape {
    BoxShape {
        look: ShapeLook {
            geometry: Geometry::Preset {
                name: "rect".to_owned(),
                adjust: Vec::new(),
            },
            fill,
            line,
        },
        xform: Xform::default(),
        fill_other: false,
        text_color: None,
    }
}

/// Fill the shape or text box that starts at `at` with `fill`, a solid
/// colour (its alpha is kept), or with nothing. Returns whether anything
/// changed: false where there is no such drawing, it is not
/// [`can_style`], or it has that fill already.
pub fn set_shape_fill(doc: &mut Document, at: &Pos, fill: Option<Rgba>) -> bool {
    with_drawing(doc, at, |drawing| {
        let now = fill.map_or(FillState::None, FillState::Solid);
        if shape_fill(drawing) == Some(now) || !can_style(drawing) {
            return false;
        }
        match &mut drawing.content {
            DrawingContent::Graphic(Graphic::Shape(shape)) => {
                let shape = Arc::make_mut(shape);
                shape.look.fill = fill;
                shape.fill_other = false;
            }
            DrawingContent::TextBox(text_box) => {
                text_box.fill = fill;
                if let Some(shape) = &mut text_box.shape {
                    let shape = Arc::make_mut(shape);
                    shape.look.fill = fill;
                    shape.fill_other = false;
                }
            }
            _ => return false,
        }
        true
    })
}

/// Give the shape or text box that starts at `at` the outline `line`
/// (its width is held between [`MIN_LINE`] and [`MAX_LINE`]), or none. The
/// arrow heads of a line stay. Returns whether anything changed.
pub fn set_shape_line(doc: &mut Document, at: &Pos, line: Option<LineStyle>) -> bool {
    let line = line.and_then(|line| {
        line.width.is_finite().then_some(LineStyle {
            width: line.width.clamp(MIN_LINE, MAX_LINE),
            ..line
        })
    });
    with_drawing(doc, at, |drawing| {
        if shape_line(drawing) == Some(line) || !can_style(drawing) {
            return false;
        }
        let outline = |old: Option<&Outline>| {
            line.map(|l| Outline {
                width: l.width,
                color: l.color,
                dash: l.dash,
                head: old.and_then(|o| o.head),
                tail: old.and_then(|o| o.tail),
            })
        };
        match &mut drawing.content {
            DrawingContent::Graphic(Graphic::Shape(shape)) => {
                let shape = Arc::make_mut(shape);
                shape.look.line = outline(shape.look.line.as_ref());
            }
            DrawingContent::TextBox(text_box) => {
                text_box.line = line.map(|l| Border {
                    style: BorderStyle::Single,
                    width: l.width as f32,
                    color: Some(l.color),
                    space: 0.0,
                });
                match &mut text_box.shape {
                    Some(shape) => {
                        let shape = Arc::make_mut(shape);
                        shape.look.line = outline(shape.look.line.as_ref());
                    }
                    // A dashed outline is more than the plain rectangle.
                    None if line.is_some_and(|l| l.dash != Dash::Solid) => {
                        text_box.shape = Some(Arc::new(rect_shape(text_box.fill, outline(None))));
                    }
                    None => {}
                }
            }
            _ => return false,
        }
        true
    })
}

// ---------------------------------------------------------------------------
// New shapes
// ---------------------------------------------------------------------------

/// `colour` with its light turned to `share` (0.5 is Word's `shade 50%`),
/// worked out in linear light as DrawingML says.
fn shaded(color: Rgba, share: f64) -> Rgba {
    let to_linear = |v: u8| {
        let c = f64::from(v) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let from_linear = |c: f64| {
        let c = c.clamp(0.0, 1.0);
        let v = if c <= 0.003_130_8 {
            c * 12.92
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        };
        (v * 255.0).round() as u8
    };
    [
        from_linear(to_linear(color[0]) * share),
        from_linear(to_linear(color[1]) * share),
        from_linear(to_linear(color[2]) * share),
        color[3],
    ]
}

/// The room kept clear around a shape that text wraps around: unused for
/// shapes made here, which float in front of the text.
fn new_float() -> Float {
    Float {
        x: FloatAxis {
            from: FloatFrom::Text,
            at: FloatAt::Offset(0),
        },
        y: FloatAxis {
            from: FloatFrom::Text,
            at: FloatAt::Offset(0),
        },
        wrap: Wrap::None,
        wrap_text: WrapText::BothSides,
        behind: false,
        distance: [0; 4],
        polygon: None,
    }
}

/// Whether [`insert_shape`] works at `at`: in a paragraph of the body that is
/// not in a table.
pub fn can_insert_shape(doc: &Document, at: &Pos) -> bool {
    super::can_insert_text_box(doc, at)
}

/// Put a new shape in the paragraph at `at`, anchored at that place:
/// floating in front of the text, 72 points square (a line 72 long and
/// flat), its left edge at the character and its top at the top of the
/// line. Shapes are filled with the theme's first accent colour and have a
/// 1 point outline of a darker shade of it (lines: the accent colour; an
/// arrow has a head at its end). Returns the position just before the
/// object character; the object is the selection to give the user.
/// `None` where [`can_insert_shape`] says no.
pub fn insert_shape(doc: &mut Document, at: &Pos, kind: ShapeKind) -> Option<Pos> {
    if !can_insert_shape(doc, at) {
        return None;
    }
    let accent = doc.settings.theme_accent1.unwrap_or(DEFAULT_ACCENT);
    let p = doc.paragraph_mut(&at.path)?;
    let offset = snap(p, at.offset, false);
    let mut look = p.base.clone();
    look.size = p.look_at(offset).size;
    let line_color = if kind.is_line() {
        accent
    } else {
        shaded(accent, 0.5)
    };
    let outline = Outline {
        width: 1.0,
        color: line_color,
        dash: Dash::Solid,
        head: None,
        tail: (kind == ShapeKind::Arrow).then_some(Arrow {
            kind: ArrowKind::Triangle,
            width: ArrowSize::Medium,
            length: ArrowSize::Medium,
        }),
    };
    let shape = BoxShape {
        look: ShapeLook {
            geometry: Geometry::Preset {
                name: kind.preset().to_owned(),
                adjust: Vec::new(),
            },
            fill: (!kind.is_line()).then_some(accent),
            line: Some(outline),
        },
        xform: Xform::default(),
        fill_other: false,
        text_color: None,
    };
    let drawing = Drawing {
        size: (SHAPE_SIZE, if kind.is_line() { 0 } else { SHAPE_SIZE }),
        content: DrawingContent::Graphic(Graphic::Shape(Arc::new(shape))),
        float: Some(new_float()),
        alt: None,
        vml: false,
    };
    let run = Run::object(Inline::Drawing(Arc::new(drawing)), look);
    let index = insert_index(p, offset);
    p.runs.insert(index, run);
    Some(Pos::new(at.path.clone(), offset))
}

/// [`insert_shape`]; with `who` it is a tracked insertion of the object,
/// like a picture.
pub fn insert_shape_recorded(
    doc: &mut Document,
    who: Option<&Reviewer>,
    at: &Pos,
    kind: ShapeKind,
) -> Option<Pos> {
    let start = insert_shape(doc, at, kind)?;
    if let Some(who) = who {
        let len = doc
            .paragraph(&start.path)
            .and_then(|p| {
                let mut offset = 0;
                p.runs.iter().find_map(|run| {
                    let here = offset;
                    offset += run.text.len();
                    (here == start.offset).then_some(run.text.len())
                })
            })
            .unwrap_or(0);
        let end = Pos::new(start.path.clone(), start.offset + len);
        super::record::mark_inserted(doc, who, &start, &end);
    }
    Some(start)
}

// ---------------------------------------------------------------------------
// Text in a shape
// ---------------------------------------------------------------------------

/// What a text box has between its outline and its text: Word's tenth of an
/// inch at the sides, a twentieth above and below (EMU).
const INSETS: [i64; 4] = [91_440, 45_720, 91_440, 45_720];

/// Whether [`add_shape_text`] works for the drawing at `at`: a shape that
/// is not a line, can be edited, is in the body or in a header or footer,
/// and has no text yet.
pub fn can_add_shape_text(doc: &Document, at: &Pos) -> bool {
    (at.path.story.is_body() || at.path.story.is_marginal())
        && drawing_at(doc, at).is_some_and(|drawing| {
            drawing_editable(drawing)
                && graphic_kind(drawing) == Some(GraphicKind::Shape)
                && matches!(&drawing.content, DrawingContent::Graphic(Graphic::Shape(shape))
                    if !matches!(&shape.look.geometry, Geometry::Custom(_)))
        })
}

/// Give the shape that starts at `at` an empty text: it becomes a text box
/// that is drawn as the shape was, with one empty paragraph. Returns the
/// story of the text; its start is where the caret goes. `None` where
/// [`can_add_shape_text`] says no.
pub fn add_shape_text(doc: &mut Document, at: &Pos) -> Option<StoryId> {
    if !can_add_shape_text(doc, at) {
        return None;
    }
    let p = doc.paragraph(&at.path)?;
    let mut look = p.base.clone();
    look.size = p.look_at(at.offset).size;
    let inner = Paragraph {
        runs: Vec::new(),
        base: look.clone(),
        mark: look,
        ..Paragraph::default()
    };
    let changed = with_drawing(doc, at, |drawing| {
        let DrawingContent::Graphic(Graphic::Shape(shape)) = &drawing.content else {
            return false;
        };
        let line = shape.look.line.as_ref().map(|outline| Border {
            style: BorderStyle::Single,
            width: outline.width as f32,
            color: Some(outline.color),
            space: 0.0,
        });
        let text_box = TextBox {
            blocks: vec![crate::Block::paragraph(inner)],
            fill: shape.look.fill,
            line,
            insets: INSETS,
            autofit: false,
            shape: Some(shape.clone()),
            direction: crate::TextDir::Horizontal,
        };
        drawing.content = DrawingContent::TextBox(text_box);
        true
    });
    if !changed {
        return None;
    }
    super::text_box_story_at(doc, at)
}

#[cfg(test)]
#[path = "shapes_tests.rs"]
mod tests;
