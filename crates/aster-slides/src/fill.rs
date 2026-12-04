//! What the fill of a shape, a table cell or a background is made of beyond
//! a colour: gradients (linear and path), pictures (stretched or tiled), and
//! the shadow a shape casts.

use std::sync::Arc;

use crate::Rgba;

/// The shape of a path gradient (`a:path`): `circle` runs outwards from its
/// focus in ellipses, `rect` and `shape` in nested rectangles and copies of
/// the outline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GradientPath {
    Circle,
    Rect,
    Shape,
}

impl GradientPath {
    /// The kind a `path` value names; unknown names are `None`.
    pub fn from_name(name: &str) -> Option<GradientPath> {
        match name.trim() {
            "circle" => Some(GradientPath::Circle),
            "rect" => Some(GradientPath::Rect),
            "shape" => Some(GradientPath::Shape),
            _ => None,
        }
    }
}

/// A gradient (`a:gradFill`).
#[derive(Clone, Debug, PartialEq)]
pub struct Gradient {
    /// Position (0 to 1) and colour, in order of position. For a path
    /// gradient position 0 is at the focus and 1 at the edge.
    pub stops: Vec<(f32, Rgba)>,
    /// The direction of a linear gradient in degrees, clockwise from left
    /// to right.
    pub angle: f64,
    /// `None` for a linear gradient.
    pub path: Option<GradientPath>,
    /// `scaled`: the angle is that of a square, stretched with the shape.
    pub scaled: bool,
    /// `rotWithShape`: the gradient turns with the shape.
    pub rotate_with_shape: bool,
    /// For a path gradient the focus (`a:fillToRect`): the shares of the
    /// shape's width and height that are left, above, right and below it.
    pub focus: [f32; 4],
}

impl Gradient {
    /// A linear gradient the way PowerPoint writes one it makes itself:
    /// turning with the shape, not scaled.
    pub fn linear(stops: Vec<(f32, Rgba)>, angle: f64) -> Self {
        Self {
            stops,
            angle,
            ..Self::default()
        }
    }

    /// The centre of the focus of a path gradient, as shares of the shape.
    pub fn focus_point(&self) -> (f64, f64) {
        let [l, t, r, b] = self.focus.map(f64::from);
        ((l + (1.0 - r)) / 2.0, (t + (1.0 - b)) / 2.0)
    }
}

impl Default for Gradient {
    fn default() -> Self {
        Self {
            stops: Vec::new(),
            angle: 0.0,
            path: None,
            scaled: false,
            rotate_with_shape: true,
            focus: [0.5; 4],
        }
    }
}

/// How a picture fills an area.
#[derive(Clone, Debug, PartialEq)]
pub enum PictureMode {
    /// `a:stretch`: the picture is stretched over the area inset by these
    /// shares of its width and height (left, top, right, bottom;
    /// `a:fillRect`), negative where it runs over.
    Stretch { insets: [f64; 4] },
    /// `a:tile`: copies side by side.
    Tile(Tile),
}

impl Default for PictureMode {
    fn default() -> Self {
        PictureMode::Stretch { insets: [0.0; 4] }
    }
}

/// The copies of a tiled picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    /// Where the first copy is, EMU from the aligned corner (`tx`, `ty`).
    pub offset: (i64, i64),
    /// How much the copies are scaled (`sx`, `sy`; 1 is as large as the
    /// picture's own size at 96 dpi).
    pub scale: (f64, f64),
    /// Every other copy is mirrored, across and down (`flip`).
    pub flip: (bool, bool),
    /// Which corner or edge the copies start from (`algn`), as the share of
    /// the area from the left and from the top: 0, 0.5 or 1.
    pub align: (f32, f32),
}

impl Default for Tile {
    fn default() -> Self {
        Self {
            offset: (0, 0),
            scale: (1.0, 1.0),
            flip: (false, false),
            align: (0.0, 0.0),
        }
    }
}

/// A picture as a fill (`a:blipFill`): the file's bytes, decoded when drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct PictureFill {
    pub image: Arc<[u8]>,
    /// Shares of the picture cut off the left, top, right and bottom
    /// (`a:srcRect`).
    pub crop: [f64; 4],
    pub mode: PictureMode,
    /// 0 to 1 (`a:alphaModFix`).
    pub alpha: f32,
}

impl PictureFill {
    /// A picture stretched over the whole area, opaque.
    pub fn new(image: Arc<[u8]>) -> Self {
        Self {
            image,
            crop: [0.0; 4],
            mode: PictureMode::default(),
            alpha: 1.0,
        }
    }
}

/// An outer shadow (`a:outerShdw`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    /// With its alpha.
    pub color: Rgba,
    /// EMU: how far the edge is blurred (`blurRad`).
    pub blur: i64,
    /// EMU: how far the shadow is from the shape (`dist`).
    pub distance: i64,
    /// Degrees clockwise from the right (`dir`).
    pub direction: f64,
    /// `rotWithShape`: the direction turns with the shape.
    pub rotate_with_shape: bool,
}
