//! The shapes of a presentation on the wire (`api/protocol.md`,
//! "Presentations"): the views a client draws, the changes it sends and the
//! patch every applied change carries.

use serde::{Deserialize, Deserializer, Serialize};

pub type SlideId = u32;
pub type ShapeId = u32;

/// Tells an absent field (the `default`) from one that is `null`.
fn double<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

// --- Views ---

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutInfo {
    pub id: u32,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SlidesInfo {
    pub id: String,
    pub title: String,
    pub seq: u64,
    pub size: Size,
    pub slides: Vec<SlideId>,
    pub layouts: Vec<LayoutInfo>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FillView {
    Solid {
        color: String,
    },
    Gradient {
        angle: f64,
        stops: Vec<StopView>,
    },
    Picture {
        media: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StopView {
    pub at: f64,
    pub color: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DashView {
    Dash,
    Dot,
    DashDot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArrowHead {
    Triangle,
    Arrow,
    Stealth,
    Diamond,
    Oval,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stroke {
    pub color: String,
    pub width: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dash: Option<DashView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<ArrowHead>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tail: Option<ArrowHead>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shade {
    Darken,
    DarkenLess,
    Lighten,
    LightenLess,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShapePath {
    pub d: String,
    pub fill: bool,
    pub stroke: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shade: Option<Shade>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    Top,
    Middle,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListType {
    Bullet,
    Number,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Va {
    Sup,
    Sub,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoxView {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SlideSpan {
    pub t: String,
    pub size: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub b: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub i: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub u: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub s: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub va: Option<Va>,
    pub color: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bg: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SlidePara {
    pub align: Align,
    pub level: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list: Option<ListType>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<String>,
    pub margin: f64,
    pub indent: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<f64>,
    pub spans: Vec<SlideSpan>,
    pub end_size: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextBodyView {
    #[serde(default, rename = "box", skip_serializing_if = "Option::is_none")]
    pub rect: Option<BoxView>,
    pub insets: [f64; 4],
    pub anchor: Anchor,
    pub wrap: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vertical: Option<bool>,
    pub paras: Vec<SlidePara>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CellView {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub span: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_span: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub covered: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<FillView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub borders: Option<[Option<Stroke>; 4]>,
    pub text: TextBodyView,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RowView {
    pub height: f64,
    pub cells: Vec<CellView>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TableGrid {
    pub cols: Vec<f64>,
    pub rows: Vec<RowView>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShapeKind {
    Shape,
    Line,
    Picture,
    Table,
    Chart,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaceholderKind {
    Title,
    Body,
    Footer,
    Other,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PictureView {
    pub media: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop: Option<[f64; 4]>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShapeView {
    pub id: ShapeId,
    pub kind: ShapeKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<PlaceholderKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<u32>,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rot: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flip_h: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flip_v: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paths: Option<Vec<ShapePath>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<FillView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<Stroke>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<TextBodyView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<PictureView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<TableGrid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SlideView {
    pub id: SlideId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<u32>,
    pub notes: String,
    pub background: Option<FillView>,
    pub inherited: Vec<ShapeView>,
    pub shapes: Vec<ShapeView>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SlidesInfoParams {
    pub doc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SlidesInfoResult {
    pub info: SlidesInfo,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SlidesReadParams {
    pub doc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SlidesReadResult {
    pub seq: u64,
    pub total: u64,
    pub slides: Vec<SlideView>,
}

// --- Changes ---

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SolidColor {
    #[serde(rename = "type")]
    pub kind: SolidTag,
    pub color: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SolidTag {
    Solid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NewKind {
    Text,
    Rect,
    RoundRect,
    Ellipse,
    Triangle,
    RightArrow,
    Line,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NewShape {
    pub kind: NewKind,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LineSet {
    pub color: String,
    pub width: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ShapeSet {
    pub id: ShapeId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub w: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub h: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rot: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flip_h: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flip_v: Option<bool>,
    #[serde(
        default,
        deserialize_with = "double",
        skip_serializing_if = "Option::is_none"
    )]
    pub fill: Option<Option<SolidColor>>,
    #[serde(
        default,
        deserialize_with = "double",
        skip_serializing_if = "Option::is_none"
    )]
    pub line: Option<Option<LineSet>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SpanSet {
    pub t: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub b: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub i: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub u: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub s: Option<bool>,
    #[serde(
        default,
        deserialize_with = "double",
        skip_serializing_if = "Option::is_none"
    )]
    pub va: Option<Option<Va>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(
        default,
        deserialize_with = "double",
        skip_serializing_if = "Option::is_none"
    )]
    pub bg: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    #[serde(
        default,
        deserialize_with = "double",
        skip_serializing_if = "Option::is_none"
    )]
    pub link: Option<Option<String>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ParaSet {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub align: Option<Align>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<u32>,
    #[serde(
        default,
        deserialize_with = "double",
        skip_serializing_if = "Option::is_none"
    )]
    pub list: Option<Option<ListType>>,
    pub spans: Vec<SpanSet>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CellRef {
    pub row: u32,
    pub col: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrderTo {
    Front,
    Back,
    Forward,
    Backward,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SlidesOp {
    AddSlide {
        id: SlideId,
        after: Option<SlideId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        layout: Option<u32>,
    },
    DuplicateSlide {
        slide: SlideId,
        id: SlideId,
    },
    DeleteSlides {
        slides: Vec<SlideId>,
    },
    MoveSlides {
        slides: Vec<SlideId>,
        after: Option<SlideId>,
    },
    SetSlide {
        slide: SlideId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hidden: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        notes: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        layout: Option<u32>,
        #[serde(
            default,
            deserialize_with = "double",
            skip_serializing_if = "Option::is_none"
        )]
        background: Option<Option<SolidColor>>,
    },
    AddShape {
        slide: SlideId,
        id: ShapeId,
        shape: NewShape,
    },
    DuplicateShapes {
        slide: SlideId,
        shapes: Vec<ShapeId>,
        ids: Vec<ShapeId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<SlideId>,
        dx: f64,
        dy: f64,
    },
    SetShapes {
        slide: SlideId,
        shapes: Vec<ShapeSet>,
    },
    DeleteShapes {
        slide: SlideId,
        shapes: Vec<ShapeId>,
    },
    Order {
        slide: SlideId,
        shapes: Vec<ShapeId>,
        to: OrderTo,
    },
    SetText {
        slide: SlideId,
        shape: ShapeId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cell: Option<CellRef>,
        paras: Vec<ParaSet>,
    },
    Batch {
        ops: Vec<SlidesOp>,
    },
}

/// The `type` words of a presentation's changes (`batch` is told by its
/// first member).
pub const SLIDES_TYPES: &[&str] = &[
    "add_slide",
    "duplicate_slide",
    "delete_slides",
    "move_slides",
    "set_slide",
    "add_shape",
    "duplicate_shapes",
    "set_shapes",
    "delete_shapes",
    "order",
    "set_text",
];

/// Is this JSON a presentation's change? A `batch` is one when its first
/// member is.
pub fn is_slides_type(value: &serde_json::Value) -> bool {
    let word = value.get("type").and_then(serde_json::Value::as_str);
    match word {
        Some("batch") => value
            .get("ops")
            .and_then(serde_json::Value::as_array)
            .and_then(|ops| ops.first())
            .is_some_and(is_slides_type),
        Some(word) => SLIDES_TYPES.contains(&word),
        None => false,
    }
}

// --- What was applied ---

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ShapesPatch {
    pub slide: SlideId,
    pub set: Vec<ShapeView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<Vec<ShapeId>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SlidesPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<Vec<SlideId>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slides: Option<Vec<SlideView>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shapes: Option<Vec<ShapesPatch>>,
}

/// Where someone is in a presentation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SlidesPresence {
    pub slide: Option<SlideId>,
    pub shapes: Vec<ShapeId>,
    pub editing: Option<ShapeId>,
}
