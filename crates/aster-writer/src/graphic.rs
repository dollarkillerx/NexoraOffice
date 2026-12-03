//! Graphics that are drawn rather than shown as a grey frame: shapes,
//! groups, canvases, charts and diagrams.
//!
//! These are read from a file and drawn. They can be selected, moved,
//! resized, wrapped and given another fill and line like a picture
//! ([`crate::edit::drawing_editable`]), but the saver keeps the bytes of the
//! drawing as they were and patches only the extent, the place, the wrap
//! and the fill and line of the shape. A [`Graphic`] sits in
//! a [`crate::Drawing`] as [`crate::DrawingContent::Graphic`]. Lengths are
//! EMU, angles degrees, line widths points.
//!
//! The outlines of preset shapes and custom geometry are in `aster-shapes`
//! and its types are used here as they are.

use std::sync::Arc;

pub use aster_shapes::{Arrow, ArrowKind, ArrowSize, CustomPath, Dash};

use crate::{Block, Picture, Rgba};

/// The most children a group has, counted over all its nested groups.
pub const MAX_CHILDREN: usize = 2_000;
/// The deepest nesting of groups that is read.
pub const MAX_GROUP_DEPTH: usize = 8;

/// A graphic that is drawn from the model.
#[derive(Clone, Debug, PartialEq)]
pub enum Graphic {
    /// One shape (`wps:wsp` without text) filling the drawing's frame.
    Shape(Arc<BoxShape>),
    /// A group (`wpg:wgp`), a canvas (`wpc:wpc`), a locked canvas
    /// (`a:lockedCanvas`) or the drawing of a SmartArt diagram
    /// (`dsp:drawing`): children placed in the frame of the drawing.
    Group { group: Arc<Group>, xform: Xform },
    /// A chart (`c:chart`) with the values its part saved.
    Chart(Arc<aster_sheets::chart::Chart>),
}

/// How a shape is turned about its centre: rotation first (clockwise), the
/// flips are applied before it.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Xform {
    /// Degrees, clockwise.
    pub rotation: f64,
    pub flip_h: bool,
    pub flip_v: bool,
}

impl Xform {
    pub fn is_identity(&self) -> bool {
        self.rotation == 0.0 && !self.flip_h && !self.flip_v
    }
}

/// The outline of a shape.
#[derive(Clone, Debug, PartialEq)]
pub enum Geometry {
    /// A preset shape (`a:prstGeom`) by its name, with the adjust values
    /// the file gives (`a:gd name="adj" fmla="val 25000"`).
    Preset {
        name: String,
        adjust: Vec<(String, f64)>,
    },
    /// Custom geometry (`a:custGeom`).
    Custom(Vec<CustomPath>),
}

/// The outline (the line) of a shape.
#[derive(Clone, Debug, PartialEq)]
pub struct Outline {
    /// Points.
    pub width: f64,
    pub color: Rgba,
    pub dash: Dash,
    /// At the start of an open path (`a:headEnd`).
    pub head: Option<Arrow>,
    /// At the end of an open path (`a:tailEnd`).
    pub tail: Option<Arrow>,
}

/// How a shape looks. A gradient fill is its first stop's colour, a
/// picture fill a flat colour; text, shadow, glow and the like are not
/// part of it.
#[derive(Clone, Debug, PartialEq)]
pub struct ShapeLook {
    pub geometry: Geometry,
    pub fill: Option<Rgba>,
    pub line: Option<Outline>,
}

/// A shape that fills the frame of its drawing (or, for a text box, of the
/// box).
#[derive(Clone, Debug, PartialEq)]
pub struct BoxShape {
    pub look: ShapeLook,
    pub xform: Xform,
    /// The fill the file gives is not one solid colour (a gradient, a
    /// pattern or a picture): `look.fill` is then only its first colour,
    /// and a fill query says "other" until the user chooses a colour.
    pub fill_other: bool,
    /// The colour of the text in this shape where the text has none of its
    /// own: the font colour of the shape's style (`a:fontRef` of
    /// `wps:style`, white on the dark fill of a default shape). `None` for
    /// automatic (black, or white on a dark background). Never written back
    /// into the text.
    pub text_color: Option<Rgba>,
}

/// Where text sits in a shape that is taller than it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TextAnchor {
    #[default]
    Top,
    Middle,
    Bottom,
}

/// Text on a shape inside a group: laid out for drawing only; it is not
/// edited and not found by a search.
#[derive(Clone, Debug, PartialEq)]
pub struct ShapeText {
    pub blocks: Vec<Block>,
    /// Left, top, right, bottom, EMU.
    pub insets: [i64; 4],
    pub anchor: TextAnchor,
    /// The rectangle the text is laid out in, when it is not the shape's
    /// frame (`dsp:txXfrm` of a diagram), in the same space.
    pub frame: Option<Frame>,
}

/// A place and size in the child space of the group the node is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Shape {
        look: ShapeLook,
        text: Option<ShapeText>,
    },
    Picture(Picture),
    Group(Group),
}

/// One child of a group.
#[derive(Clone, Debug, PartialEq)]
pub struct Child {
    pub frame: Frame,
    pub xform: Xform,
    pub node: Node,
}

/// Children, with the rectangle of their own coordinate space that is put
/// into the frame of the group (`a:chOff` and `a:chExt`).
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub child_off: (i64, i64),
    pub child_ext: (i64, i64),
    pub children: Vec<Child>,
}

impl Group {
    /// How many nodes there are under this group, itself not counted.
    pub fn count(&self) -> usize {
        self.children
            .iter()
            .map(|c| match &c.node {
                Node::Group(g) => 1 + g.count(),
                _ => 1,
            })
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counting_nested_children() {
        let shape = Node::Shape {
            look: ShapeLook {
                geometry: Geometry::Preset {
                    name: "rect".into(),
                    adjust: vec![],
                },
                fill: None,
                line: None,
            },
            text: None,
        };
        let frame = Frame {
            x: 0,
            y: 0,
            w: 1,
            h: 1,
        };
        let child = |node| Child {
            frame,
            xform: Xform::default(),
            node,
        };
        let inner = Group {
            child_off: (0, 0),
            child_ext: (1, 1),
            children: vec![child(shape.clone())],
        };
        let outer = Group {
            child_off: (0, 0),
            child_ext: (1, 1),
            children: vec![child(shape), child(Node::Group(inner))],
        };
        assert_eq!(outer.count(), 3);
        assert!(Xform::default().is_identity());
    }
}
