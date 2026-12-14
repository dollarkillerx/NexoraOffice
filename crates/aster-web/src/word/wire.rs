//! The shapes of a Word document on the wire (`api/protocol.md`, "Word
//! documents"): the views a client draws, the changes it sends and the patch
//! every applied change carries.

use serde::{Deserialize, Deserializer, Serialize};

use crate::protocol::TextEdit;

pub type BlockId = String;

/// Tells an absent field (the `default`) from one that is `null`.
fn double<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

// --- Views ---

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Va {
    Sup,
    Sub,
}

/// How text looks. In a paragraph's `look` every field that applies is
/// given; a span gives only the fields that differ from its paragraph's.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Look {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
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
    #[serde(
        default,
        deserialize_with = "double",
        skip_serializing_if = "Option::is_none"
    )]
    pub color: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "double",
        skip_serializing_if = "Option::is_none"
    )]
    pub bg: Option<Option<String>>,
}

impl Look {
    pub fn is_empty(&self) -> bool {
        *self == Look::default()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Obj {
    Picture {
        media: String,
        width: f64,
        height: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        alt: Option<String>,
    },
    Note {
        label: String,
    },
    Other {
        label: String,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Span {
    pub t: String,
    #[serde(flatten)]
    pub look: Look,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub obj: Option<Obj>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewAlign {
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Indent {
    pub left: f64,
    pub right: f64,
    pub first: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Space {
    pub before: f64,
    pub after: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListKindView {
    Bullet,
    Number,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ListView {
    pub kind: ListKindView,
    pub level: u32,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ParaView {
    pub id: BlockId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heading: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub align: Option<ViewAlign>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub indent: Option<Indent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<Space>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list: Option<ListView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_break: Option<bool>,
    pub look: Look,
    pub spans: Vec<Span>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MergeView {
    Start,
    Cont,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValignView {
    Top,
    Middle,
    Bottom,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LineView {
    pub width: f64,
    pub color: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TableCellView {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub span: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge: Option<MergeView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bg: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valign: Option<ValignView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub borders: Option<[Option<LineView>; 4]>,
    pub blocks: Vec<BlockView>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TableRowView {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    pub cells: Vec<TableCellView>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TableView {
    pub id: BlockId,
    pub cols: Vec<f64>,
    pub rows: Vec<TableRowView>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
#[allow(clippy::large_enum_variant)]
pub enum BlockView {
    #[serde(rename = "p")]
    Para(ParaView),
    #[serde(rename = "table")]
    Table(TableView),
}

impl BlockView {
    pub fn id(&self) -> &str {
        match self {
            BlockView::Para(p) => &p.id,
            BlockView::Table(t) => &t.id,
        }
    }
}

// --- Info and reading ---

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Margin {
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub left: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PageView {
    pub width: f64,
    pub height: f64,
    pub margin: Margin,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StyleChoice {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heading: Option<u32>,
    /// The style of a paragraph that names none.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub default: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    pub headers_footers: bool,
    pub footnotes: u32,
    pub comments: u32,
    pub tracked_changes: bool,
    pub drawings: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WriterInfo {
    pub id: String,
    pub title: String,
    pub seq: u64,
    pub blocks: u64,
    pub page: PageView,
    pub styles: Vec<StyleChoice>,
    pub kept: Kept,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WriterInfoParams {
    pub doc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WriterInfoResult {
    pub info: WriterInfo,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WriterBlocksParams {
    pub doc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WriterBlocksResult {
    pub seq: u64,
    pub total: u64,
    pub blocks: Vec<BlockView>,
}

// --- Changes ---

/// Fields present are set; the others stay.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LookPatch {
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
    #[serde(
        default,
        deserialize_with = "double",
        skip_serializing_if = "Option::is_none"
    )]
    pub color: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "double",
        skip_serializing_if = "Option::is_none"
    )]
    pub bg: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    #[serde(
        default,
        deserialize_with = "double",
        skip_serializing_if = "Option::is_none"
    )]
    pub link: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clear: Option<bool>,
}

impl LookPatch {
    pub fn is_empty(&self) -> bool {
        *self == LookPatch::default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListChoice {
    Bullet,
    Number,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ParaPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub align: Option<ViewAlign>,
    #[serde(
        default,
        deserialize_with = "double",
        skip_serializing_if = "Option::is_none"
    )]
    pub list: Option<Option<ListChoice>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_break: Option<bool>,
}

impl ParaPatch {
    pub fn is_empty(&self) -> bool {
        *self == ParaPatch::default()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    After(BlockId),
    Before(BlockId),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum NewBlock {
    #[serde(rename = "p")]
    Para {
        id: BlockId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        style: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        look: Option<LookPatch>,
    },
    #[serde(rename = "table")]
    Table { id: BlockId, rows: u32, cols: u32 },
}

impl NewBlock {
    pub fn id(&self) -> &str {
        match self {
            NewBlock::Para { id, .. } | NewBlock::Table { id, .. } => id,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TableDo {
    Insert,
    Delete,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WriterOp {
    Text {
        block: BlockId,
        edits: Vec<TextEdit>,
    },
    Look {
        block: BlockId,
        from: u64,
        to: u64,
        set: LookPatch,
    },
    Para {
        blocks: Vec<BlockId>,
        set: ParaPatch,
    },
    Split {
        block: BlockId,
        at: u64,
        id: BlockId,
    },
    Join {
        block: BlockId,
        next: BlockId,
    },
    Add {
        at: Place,
        blocks: Vec<NewBlock>,
    },
    Remove {
        blocks: Vec<BlockId>,
    },
    Rows {
        table: BlockId,
        at: u64,
        count: u64,
        #[serde(rename = "do")]
        action: TableDo,
    },
    Columns {
        table: BlockId,
        at: u64,
        count: u64,
        #[serde(rename = "do")]
        action: TableDo,
    },
    Batch {
        ops: Vec<WriterOp>,
    },
}

impl WriterOp {
    /// The `type` word of the change, for the history.
    pub fn type_word(&self) -> &'static str {
        match self {
            WriterOp::Text { .. } => "text",
            WriterOp::Look { .. } => "look",
            WriterOp::Para { .. } => "para",
            WriterOp::Split { .. } => "split",
            WriterOp::Join { .. } => "join",
            WriterOp::Add { .. } => "add",
            WriterOp::Remove { .. } => "remove",
            WriterOp::Rows { .. } => "rows",
            WriterOp::Columns { .. } => "columns",
            WriterOp::Batch { .. } => "batch",
        }
    }

    /// The members of a batch, or the change itself as the only member.
    pub fn members(&self) -> &[WriterOp] {
        match self {
            WriterOp::Batch { ops } => ops,
            other => std::slice::from_ref(other),
        }
    }
}

// --- What was applied ---

/// Where a new block of a patch goes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placed {
    pub id: BlockId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<BlockId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<BlockId>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WriterPatch {
    pub blocks: Vec<BlockView>,
    pub placed: Vec<Placed>,
    pub removed: Vec<BlockId>,
}

// --- Presence ---

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WriterPos {
    pub block: BlockId,
    pub at: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WriterCursor {
    pub anchor: WriterPos,
    pub head: WriterPos,
    pub seq: u64,
}

/// Where someone is in a Word document; `null` before the first report.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WriterPresence {
    pub cursor: Option<WriterCursor>,
}
