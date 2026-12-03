//! What a laid-out page is made of: a display list in paint order.
//!
//! Units are points (1/72 inch) with the origin at the page's top-left
//! corner and y growing downwards.

use std::ops::Range;
use std::sync::Arc;

use aster_text::{Leader, Paragraph};

pub type Rgba = [u8; 4];

/// A rectangle, `x0 <= x1` and `y0 <= y1`.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl Rect {
    pub fn new(x0: f32, y0: f32, x1: f32, y1: f32) -> Self {
        Self { x0, y0, x1, y1 }
    }

    pub fn width(&self) -> f32 {
        self.x1 - self.x0
    }

    pub fn height(&self) -> f32 {
        self.y1 - self.y0
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x0 && x <= self.x1 && y >= self.y0 && y <= self.y1
    }

    pub fn intersects(&self, other: &Rect) -> bool {
        self.x0 < other.x1 && other.x0 < self.x1 && self.y0 < other.y1 && other.y0 < self.y1
    }

    pub(crate) fn shifted(&self, dy: f32) -> Rect {
        Rect::new(self.x0, self.y0 + dy, self.x1, self.y1 + dy)
    }
}

/// How a rule is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleStyle {
    Single,
    /// Two thin lines with a gap of their own width between.
    Double,
    Dotted,
    Dashed,
}

/// A paragraph's lines, shared with the layout's cache.
#[derive(Clone, Debug)]
pub struct TextItem {
    pub paragraph: Arc<Paragraph>,
    /// Where the paragraph's own origin (its top-left) is on the page; the
    /// lines of this item may start further down.
    pub x: f32,
    pub y: f32,
    /// Which lines of the paragraph are drawn here.
    pub lines: Range<usize>,
}

/// The dots, hyphens or line that fill a tab.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LeaderItem {
    pub x0: f32,
    pub x1: f32,
    pub baseline: f32,
    /// The size of the text it is in.
    pub size: f32,
    pub kind: Leader,
    pub color: Rgba,
}

/// A picture to draw stretched over `rect`; `crop` is the share cut off the
/// left, top, right and bottom of it.
#[derive(Clone, Debug)]
pub struct PictureItem {
    pub image: Arc<[u8]>,
    pub rect: Rect,
    pub crop: [f64; 4],
    /// Which drawing of the document this draws, when it has a place of its
    /// own in it; `None` for a picture inside a text box.
    pub source: Option<Arc<PictureSource>>,
}

/// Where a picture is in the document: the paragraph and the byte offset of
/// the drawing's object character in that paragraph's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PictureSource {
    pub path: aster_writer::Path,
    pub offset: usize,
}

/// A text box's background and outline. Its content follows as ordinary
/// items between a [`Item::PushClip`] and a [`Item::PopClip`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameItem {
    pub rect: Rect,
    pub fill: Option<Rgba>,
    pub line: Option<(f32, Rgba)>,
}

/// How the outline of a [`ShapeItem`] is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrokeItem {
    /// Points.
    pub width: f32,
    pub color: Rgba,
    pub dash: aster_shapes::Dash,
}

/// A path of a shape: filled, stroked, or both. The points are those of
/// `cmds` moved by `at` and are on the page; `bounds` is the rectangle the
/// drawing touches, the outline's width included.
#[derive(Clone, Debug)]
pub struct ShapeItem {
    pub at: (f32, f32),
    pub cmds: Arc<[aster_shapes::Cmd]>,
    pub fill: Option<Rgba>,
    pub stroke: Option<StrokeItem>,
    pub bounds: Rect,
}

/// A chart to draw in `rect`, from the values its part saved.
#[derive(Clone, Debug)]
pub struct ChartItem {
    pub rect: Rect,
    pub chart: Arc<aster_sheets::chart::Chart>,
}

/// Where a shape, group or chart of the document is: nothing is drawn for
/// it. The frame is what the user selects and moves; `solid` says a press
/// inside the frame is on the drawing (it has a fill, or is a group or
/// chart), not on the text behind it.
#[derive(Clone, Debug)]
pub struct ObjectItem {
    pub rect: Rect,
    pub source: Arc<PictureSource>,
    pub solid: bool,
}

/// The colour formatting marks are drawn in: a muted blue-grey.
pub const MARK_COLOR: Rgba = [0x7c, 0x8b, 0xa3, 0xff];

/// What a formatting mark shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkKind {
    /// The pilcrow at the end of a paragraph.
    Paragraph,
    /// The end of a table cell.
    CellEnd,
    /// A bent arrow at a manual line break.
    LineBreak,
    /// An arrow as wide as the tab.
    Tab,
    /// A dot in the middle of a space.
    Space,
    /// A small ring for a no-break space.
    NoBreakSpace,
    /// A dotted line with a label, from the break to the end of the text
    /// width.
    PageBreak,
    ColumnBreak,
    /// A section break; how the section after it starts says which kind.
    SectionBreak(aster_writer::SectionStart),
}

impl MarkKind {
    /// A small number for each kind, for hashing and the like.
    pub fn code(self) -> u8 {
        use aster_writer::SectionStart as S;
        match self {
            MarkKind::Paragraph => 0,
            MarkKind::CellEnd => 1,
            MarkKind::LineBreak => 2,
            MarkKind::Tab => 3,
            MarkKind::Space => 4,
            MarkKind::NoBreakSpace => 5,
            MarkKind::PageBreak => 6,
            MarkKind::ColumnBreak => 7,
            MarkKind::SectionBreak(S::NextPage) => 8,
            MarkKind::SectionBreak(S::Continuous) => 9,
            MarkKind::SectionBreak(S::EvenPage) => 10,
            MarkKind::SectionBreak(S::OddPage) => 11,
            MarkKind::SectionBreak(S::NextColumn) => 12,
        }
    }
}

/// One formatting mark (see [`Layouter::set_marks`](crate::Layouter)).
#[derive(Clone, Debug)]
pub struct MarkItem {
    pub kind: MarkKind,
    /// Left edge of the character the mark stands for (of the dotted line
    /// for a break).
    pub x: f32,
    pub baseline: f32,
    /// The width of the character's box (the dotted line's length).
    pub width: f32,
    /// The size of the text it is in.
    pub size: f32,
    /// The label on a dotted line, laid out and placed; `None` without one.
    pub label: Option<TextItem>,
}

impl MarkItem {
    /// The vertical extent the mark may touch: from `top` to `bottom`.
    pub fn span(&self) -> (f32, f32) {
        (
            self.baseline - self.size * 1.1,
            self.baseline + self.size * 0.4,
        )
    }
}

#[derive(Clone, Debug)]
pub enum Item {
    /// Shading, highlights and cell backgrounds.
    Fill {
        rect: Rect,
        color: Rgba,
    },
    /// Borders, column separators, the footnote separator.
    Rule {
        from: (f32, f32),
        to: (f32, f32),
        width: f32,
        color: Rgba,
        style: RuleStyle,
    },
    Text(TextItem),
    Leader(LeaderItem),
    Picture(PictureItem),
    Frame(FrameItem),
    /// A shape's path (see [`aster_writer::graphic`]).
    Shape(ShapeItem),
    /// A chart.
    Chart(ChartItem),
    /// The frame of a shape, group or chart (not drawn).
    Object(ObjectItem),
    /// A drawing this version does not draw (`chart`, `shape`, ...).
    Placeholder {
        rect: Rect,
        label: String,
    },
    /// A formatting mark; only there when the layout was asked for them.
    Mark(MarkItem),
    /// Everything up to the matching `PopClip` is cut to the rectangle.
    PushClip(Rect),
    PopClip,
}

impl Item {
    /// Move down by `dy`.
    pub(crate) fn shift(&mut self, dy: f32) {
        match self {
            Item::Fill { rect, .. } | Item::Placeholder { rect, .. } | Item::PushClip(rect) => {
                *rect = rect.shifted(dy)
            }
            Item::Rule { from, to, .. } => {
                from.1 += dy;
                to.1 += dy;
            }
            Item::Text(text) => text.y += dy,
            Item::Leader(leader) => leader.baseline += dy,
            Item::Picture(picture) => picture.rect = picture.rect.shifted(dy),
            Item::Frame(frame) => frame.rect = frame.rect.shifted(dy),
            Item::Shape(shape) => {
                shape.at.1 += dy;
                shape.bounds = shape.bounds.shifted(dy);
            }
            Item::Chart(chart) => chart.rect = chart.rect.shifted(dy),
            Item::Object(object) => object.rect = object.rect.shifted(dy),
            Item::Mark(mark) => {
                mark.baseline += dy;
                if let Some(label) = &mut mark.label {
                    label.y += dy;
                }
            }
            Item::PopClip => {}
        }
    }
}

#[derive(Clone, Debug)]
pub struct Page {
    pub width: f32,
    pub height: f32,
    /// The number the page shows (after restarts).
    pub number: u32,
    /// That number as written in its section's format.
    pub label: String,
    /// Which section it belongs to (an index into `Document::sections()`).
    pub section: usize,
    pub items: Vec<Item>,
}
