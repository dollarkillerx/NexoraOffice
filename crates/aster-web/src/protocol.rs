//! The shapes of `api/protocol.md`: what goes over the wire, as Rust types.
//!
//! Every type here reads from and writes back to exactly the JSON of the
//! contract (`api/examples.json` is tested against them). Fields the
//! contract calls optional are left out when empty; fields it shows as
//! `null` stay.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};

pub use crate::slides::wire::{SlidesOp, SlidesPatch, SlidesPresence};
pub use crate::word::wire::{WriterOp, WriterPatch, WriterPresence};

/// Rows and columns are zero-based, a range is inclusive at both ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Range {
    pub r0: u32,
    pub c0: u32,
    pub r1: u32,
    pub c1: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Position {
    pub r: u32,
    pub c: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UserKind {
    Person,
    Ai,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
    pub id: String,
    pub name: String,
    pub color: String,
    pub kind: UserKind,
    /// Present (and true) for a guest.
    #[serde(default, skip_serializing_if = "is_false")]
    pub guest: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// What someone may do with a doc. The order is the strength: a role
/// "at least `Edit`" is `Edit` or `Owner`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    View,
    Edit,
    Owner,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::View => "view",
            Role::Edit => "edit",
            Role::Owner => "owner",
        }
    }
}

/// A role that can be given to someone else: members and share links have
/// `edit` or `view`, never `owner`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Grant {
    View,
    Edit,
}

impl Grant {
    pub fn role(self) -> Role {
        match self {
            Grant::View => Role::View,
            Grant::Edit => Role::Edit,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Grant::View => "view",
            Grant::Edit => "edit",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "view" => Some(Grant::View),
            "edit" => Some(Grant::Edit),
            _ => None,
        }
    }
}

/// What a document is: the kind decides which methods, which changes and
/// which file it has. More kinds will follow.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocKind {
    Sheet,
    Markdown,
    Writer,
    Slides,
}

impl DocKind {
    pub fn as_str(self) -> &'static str {
        match self {
            DocKind::Sheet => "sheet",
            DocKind::Markdown => "markdown",
            DocKind::Writer => "writer",
            DocKind::Slides => "slides",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "sheet" => Some(DocKind::Sheet),
            "markdown" => Some(DocKind::Markdown),
            "writer" => Some(DocKind::Writer),
            "slides" => Some(DocKind::Slides),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocSummary {
    pub id: String,
    pub kind: DocKind,
    pub title: String,
    pub seq: u64,
    pub updated_at: i64,
    pub role: Role,
    /// The owner's display name.
    pub owner: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub id: String,
    pub username: String,
    pub display_name: String,
    pub admin: bool,
    pub disabled: bool,
    pub must_change_password: bool,
    pub created_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Guest {
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SheetMeta {
    pub id: u32,
    pub name: String,
    pub rows: u32,
    pub cols: u32,
    pub default_row_height: f64,
    pub default_col_width: f64,
    pub row_heights: Vec<(u32, f64)>,
    pub col_widths: Vec<(u32, f64)>,
    pub frozen_rows: u32,
    pub frozen_cols: u32,
    pub merges: Vec<Range>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorkbookInfo {
    pub id: String,
    pub title: String,
    pub seq: u64,
    pub sheets: Vec<SheetMeta>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VAlign {
    Top,
    Middle,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BorderStyle {
    Thin,
    Medium,
    Thick,
    Dashed,
    Dotted,
    Double,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Border {
    pub style: BorderStyle,
    pub color: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Borders {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<Border>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right: Option<Border>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bottom: Option<Border>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<Border>,
}

/// Every field is optional; absent means the default.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Style {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bold: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub italic: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub underline: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strike: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub align: Option<Align>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valign: Option<VAlign>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wrap: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_size: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number_format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border: Option<Borders>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CellKind {
    Text,
    Number,
    Bool,
    Error,
    Date,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CellView {
    pub r: u32,
    pub c: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub t: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub k: Option<CellKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub i: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub s: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tc: Option<String>,
}

/// Where someone is in a sheet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SheetPresence {
    pub sheet: Option<u32>,
    pub selection: Option<Range>,
    pub active: Option<Position>,
    pub editing: bool,
}

/// A caret and where its selection started, in the text as it was after
/// change `seq`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cursor {
    pub anchor: u64,
    pub head: u64,
    pub seq: u64,
}

/// Where someone is in a text document; `null` before the first report.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextPresence {
    pub cursor: Option<Cursor>,
}

/// Where someone is in a document; the shape goes by the document's kind.
/// A sheet's has `editing`, which no other kind's has: that is how the two
/// are told apart when a message is read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Where {
    Sheet(SheetPresence),
    /// A slide, a selection and the shape being typed in. (Before `Text`,
    /// which would take it for a text with no cursor.)
    Slides(SlidesPresence),
    Text(TextPresence),
    /// A cursor made of places in blocks. (A Word document that has no
    /// cursor yet is `Text` with none: the same JSON.)
    Writer(WriterPresence),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Presence {
    pub user: User,
    #[serde(flatten)]
    pub at: Where,
}

/// Styles by id, as the contract's `{ "7": Style }`.
pub type Styles = BTreeMap<String, Style>;

// --- Changes ---

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CellInput {
    pub r: u32,
    pub c: u32,
    pub input: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClearWhat {
    Contents,
    Formats,
    All,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    Row,
    Col,
}

/// A field that is present is set; one given as `null` goes back to the
/// default; one that is absent stays as it is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StylePatch {
    #[serde(
        default,
        deserialize_with = "double",
        skip_serializing_if = "Option::is_none"
    )]
    pub bold: Option<Option<bool>>,
    #[serde(
        default,
        deserialize_with = "double",
        skip_serializing_if = "Option::is_none"
    )]
    pub italic: Option<Option<bool>>,
    #[serde(
        default,
        deserialize_with = "double",
        skip_serializing_if = "Option::is_none"
    )]
    pub underline: Option<Option<bool>>,
    #[serde(
        default,
        deserialize_with = "double",
        skip_serializing_if = "Option::is_none"
    )]
    pub strike: Option<Option<bool>>,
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
    pub fill: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "double",
        skip_serializing_if = "Option::is_none"
    )]
    pub align: Option<Option<Align>>,
    #[serde(
        default,
        deserialize_with = "double",
        skip_serializing_if = "Option::is_none"
    )]
    pub valign: Option<Option<VAlign>>,
    #[serde(
        default,
        deserialize_with = "double",
        skip_serializing_if = "Option::is_none"
    )]
    pub wrap: Option<Option<bool>>,
    #[serde(
        default,
        deserialize_with = "double",
        skip_serializing_if = "Option::is_none"
    )]
    pub font_size: Option<Option<f64>>,
    #[serde(
        default,
        deserialize_with = "double",
        skip_serializing_if = "Option::is_none"
    )]
    pub number_format: Option<Option<String>>,
}

/// Tells an absent field (the `default`) from one that is `null`.
fn double<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Op {
    SetCells {
        sheet: u32,
        cells: Vec<CellInput>,
    },
    Clear {
        sheet: u32,
        range: Range,
        what: ClearWhat,
    },
    Format {
        sheet: u32,
        range: Range,
        style: StylePatch,
    },
    Resize {
        sheet: u32,
        axis: Axis,
        index: u32,
        count: u32,
        size: f64,
    },
    Insert {
        sheet: u32,
        axis: Axis,
        index: u32,
        count: u32,
    },
    Delete {
        sheet: u32,
        axis: Axis,
        index: u32,
        count: u32,
    },
    AddSheet {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    RenameSheet {
        sheet: u32,
        name: String,
    },
    DeleteSheet {
        sheet: u32,
    },
}

/// One edit of a text document: take `del` UTF-16 units out at `at` and put
/// `ins` in their place.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextEdit {
    pub at: u64,
    pub del: u64,
    pub ins: String,
}

/// A change of a text document. The edits are in normal form (see
/// `crate::text`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TextOp {
    Edit { edits: Vec<TextEdit> },
}

/// A change as `op.apply` carries it: a sheet's or a text document's, told
/// apart by `type`.
#[derive(Clone, Debug, PartialEq)]
pub enum DocOp {
    Sheet(Op),
    Text(TextOp),
    Writer(WriterOp),
    Slides(SlidesOp),
}

fn is_text_type(value: &serde_json::Value) -> bool {
    value.get("type").and_then(serde_json::Value::as_str) == Some("edit")
}

/// The `type` words of a Word document's changes.
const WRITER_TYPES: &[&str] = &[
    "text", "look", "para", "split", "join", "add", "remove", "rows", "columns", "batch",
];

fn is_writer_type(value: &serde_json::Value) -> bool {
    !crate::slides::wire::is_slides_type(value)
        && value
            .get("type")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|word| WRITER_TYPES.contains(&word))
}

impl From<Op> for DocOp {
    fn from(op: Op) -> Self {
        DocOp::Sheet(op)
    }
}

impl From<TextOp> for DocOp {
    fn from(op: TextOp) -> Self {
        DocOp::Text(op)
    }
}

impl From<SlidesOp> for DocOp {
    fn from(op: SlidesOp) -> Self {
        DocOp::Slides(op)
    }
}

impl From<WriterOp> for DocOp {
    fn from(op: WriterOp) -> Self {
        DocOp::Writer(op)
    }
}

impl Serialize for DocOp {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            DocOp::Sheet(op) => op.serialize(serializer),
            DocOp::Text(op) => op.serialize(serializer),
            DocOp::Writer(op) => op.serialize(serializer),
            DocOp::Slides(op) => op.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for DocOp {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let value = serde_json::Value::deserialize(deserializer)?;
        if is_text_type(&value) {
            serde_json::from_value(value)
                .map(DocOp::Text)
                .map_err(D::Error::custom)
        } else if crate::slides::wire::is_slides_type(&value) {
            serde_json::from_value(value)
                .map(DocOp::Slides)
                .map_err(D::Error::custom)
        } else if is_writer_type(&value) {
            serde_json::from_value(value)
                .map(DocOp::Writer)
                .map_err(D::Error::custom)
        } else {
            serde_json::from_value(value)
                .map(DocOp::Sheet)
                .map_err(D::Error::custom)
        }
    }
}

/// What `op.applied` carries: the change as it was made, or the undo or
/// redo that was made of an earlier one.
#[derive(Clone, Debug, PartialEq)]
pub enum AppliedOp {
    Op(Op),
    Text(TextOp),
    Writer(WriterOp),
    Slides(SlidesOp),
    Undo { target_seq: u64 },
    Redo { target_seq: u64 },
}

impl Serialize for AppliedOp {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            AppliedOp::Op(op) => op.serialize(serializer),
            AppliedOp::Text(op) => op.serialize(serializer),
            AppliedOp::Writer(op) => op.serialize(serializer),
            AppliedOp::Slides(op) => op.serialize(serializer),
            AppliedOp::Undo { target_seq } => {
                serde_json::json!({ "type": "undo", "target_seq": target_seq })
                    .serialize(serializer)
            }
            AppliedOp::Redo { target_seq } => {
                serde_json::json!({ "type": "redo", "target_seq": target_seq })
                    .serialize(serializer)
            }
        }
    }
}

impl<'de> Deserialize<'de> for AppliedOp {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let value = serde_json::Value::deserialize(deserializer)?;
        let target = |value: &serde_json::Value| {
            value
                .get("target_seq")
                .and_then(serde_json::Value::as_u64)
                .ok_or_else(|| D::Error::custom("an undo or redo needs a target_seq"))
        };
        match value.get("type").and_then(serde_json::Value::as_str) {
            Some("undo") => Ok(AppliedOp::Undo {
                target_seq: target(&value)?,
            }),
            Some("redo") => Ok(AppliedOp::Redo {
                target_seq: target(&value)?,
            }),
            Some("edit") => serde_json::from_value(value)
                .map(AppliedOp::Text)
                .map_err(D::Error::custom),
            _ if crate::slides::wire::is_slides_type(&value) => serde_json::from_value(value)
                .map(AppliedOp::Slides)
                .map_err(D::Error::custom),
            _ if is_writer_type(&value) => serde_json::from_value(value)
                .map(AppliedOp::Writer)
                .map_err(D::Error::custom),
            _ => serde_json::from_value(value)
                .map(AppliedOp::Op)
                .map_err(D::Error::custom),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SheetCells {
    pub sheet: u32,
    pub cells: Vec<CellView>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Patch {
    pub cells: Vec<SheetCells>,
    pub styles: Styles,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheets: Option<Vec<SheetMeta>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reload: Option<Vec<u32>>,
}

// --- Versions, history, tokens ---

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VersionKind {
    Named,
    Auto,
    BeforeRestore,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Author {
    pub name: String,
    pub kind: UserKind,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    pub id: String,
    pub seq: u64,
    pub name: String,
    pub kind: VersionKind,
    pub created_at: i64,
    pub by: Option<Author>,
    pub size: u64,
}

/// The type of a history entry: an op's, or `undo`, `redo`, `restore`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryType {
    SetCells,
    Clear,
    Format,
    Resize,
    Insert,
    Delete,
    AddSheet,
    RenameSheet,
    DeleteSheet,
    Edit,
    Text,
    Look,
    Para,
    Split,
    Join,
    Add,
    Remove,
    Rows,
    Columns,
    Batch,
    AddSlide,
    DuplicateSlide,
    DeleteSlides,
    MoveSlides,
    SetSlide,
    AddShape,
    DuplicateShapes,
    SetShapes,
    DeleteShapes,
    Order,
    SetText,
    Undo,
    Redo,
    Restore,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub seq: u64,
    /// The oldest change the entry stands for, when it stands for more than
    /// one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_seq: Option<u64>,
    pub at: i64,
    pub by: User,
    #[serde(rename = "type")]
    pub kind: EntryType,
    pub sheet_name: Option<String>,
    pub range: Option<String>,
    pub cells: u64,
    pub detail: Option<String>,
    /// Text documents: UTF-16 units put in and taken out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Read,
    Edit,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenInfo {
    pub id: String,
    pub name: String,
    pub scope: Scope,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
    pub calls: u64,
    pub revoked: bool,
    /// The display name of the account that made it.
    pub by: String,
}

// --- Methods: parameters and results ---

/// `session.hello` takes nothing: who the socket is comes from its session.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HelloParams {}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerInfo {
    pub version: String,
    /// The address the server was started with (`--public-url`), as an
    /// origin; left out when there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public_url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HelloResult {
    pub user: User,
    pub server: ServerInfo,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocParam {
    pub doc: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JoinResult {
    pub doc: DocSummary,
    pub users: Vec<Presence>,
    pub role: Role,
    /// A sheet's: its sheets. Other kinds read their content next.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub info: Option<WorkbookInfo>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Empty {}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ListResult {
    pub docs: Vec<DocSummary>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CreateParams {
    /// A sheet when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<DocKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

/// One document: what `doc.create` and `doc.get` answer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DocResult {
    pub doc: DocSummary,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenameParams {
    pub doc: String,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InfoParams {
    pub doc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InfoResult {
    pub info: WorkbookInfo,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CellsParams {
    pub doc: String,
    pub sheet: u32,
    pub range: Range,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CellsResult {
    pub seq: u64,
    pub range: Range,
    pub cells: Vec<CellView>,
    pub styles: Styles,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextReadParams {
    pub doc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextReadResult {
    pub seq: u64,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextChangesParams {
    pub doc: String,
    pub after_seq: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextChange {
    pub seq: u64,
    pub op_id: String,
    pub by: User,
    pub op: TextOp,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextChangesResult {
    pub changes: Vec<TextChange>,
    pub more: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ApplyParams {
    pub doc: String,
    pub op_id: String,
    pub base_seq: u64,
    pub op: DocOp,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoParams {
    pub doc: String,
    pub op_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeqResult {
    pub seq: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VersionListResult {
    pub versions: Vec<Version>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionCreateParams {
    pub doc: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VersionCreateResult {
    pub version: Version,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionRestoreParams {
    pub doc: String,
    pub version: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryParams {
    pub doc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_seq: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HistoryResult {
    pub entries: Vec<HistoryEntry>,
    pub more: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TokenListResult {
    pub tokens: Vec<TokenInfo>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenCreateParams {
    pub doc: String,
    pub name: String,
    pub scope: Scope,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TokenCreateResult {
    pub token: TokenInfo,
    pub secret: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenRevokeParams {
    pub doc: String,
    pub token: String,
}

// --- Signing in and accounts ---

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetupInfo {
    pub code_needed: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MeResult {
    pub account: Option<Account>,
    pub guest: Option<Guest>,
    pub setup: Option<SetupInfo>,
    pub server: ServerInfo,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetupParams {
    pub username: String,
    pub display_name: String,
    pub password: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoginParams {
    pub username: String,
    pub password: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountResult {
    pub account: Account,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuestParams {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuestResult {
    pub guest: Guest,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangePasswordParams {
    pub old_password: String,
    pub new_password: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateProfileParams {
    pub display_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountListResult {
    pub accounts: Vec<Account>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountCreateParams {
    pub username: String,
    pub display_name: String,
    pub password: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admin: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountUpdateParams {
    pub account: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admin: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disabled: Option<bool>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetPasswordParams {
    pub account: String,
    pub password: String,
}

// --- Sharing ---

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    pub account: String,
    pub username: String,
    pub display_name: String,
    pub role: Grant,
    pub via_link: Option<String>,
    pub added_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareLink {
    pub id: String,
    pub secret: String,
    pub role: Grant,
    pub guests: bool,
    pub created_at: i64,
    pub opens: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnerInfo {
    pub username: String,
    pub display_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareListResult {
    pub owner: OwnerInfo,
    pub members: Vec<Member>,
    pub links: Vec<ShareLink>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareAddParams {
    pub doc: String,
    pub username: String,
    pub role: Grant,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberResult {
    pub member: Member,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareRemoveParams {
    pub doc: String,
    pub account: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkCreateParams {
    pub doc: String,
    pub role: Grant,
    pub guests: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkUpdateParams {
    pub doc: String,
    pub link: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<Grant>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guests: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkResult {
    pub link: ShareLink,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkRevokeParams {
    pub doc: String,
    pub link: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretParams {
    pub secret: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeekResult {
    pub role: Grant,
    pub guests: bool,
    pub title: Option<String>,
}

// --- Notifications ---

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OpApplied {
    pub doc: String,
    pub seq: u64,
    pub op_id: String,
    pub by: User,
    pub op: AppliedOp,
    /// A sheet's or a Word document's change only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patch: Option<PatchOut>,
}

/// The patch of `op.applied`: a sheet's cells or a Word document's blocks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PatchOut {
    Sheet(Patch),
    Writer(WriterPatch),
    Slides(SlidesPatch),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CellsUpdated {
    pub doc: String,
    pub seq: u64,
    pub patch: Patch,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PresenceChanged {
    pub doc: String,
    pub presence: Presence,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UsersChanged {
    pub doc: String,
    pub users: Vec<Presence>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocRenamed {
    pub doc: String,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DocReset {
    pub doc: String,
    pub seq: u64,
    pub by: User,
    /// A sheet's only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub info: Option<WorkbookInfo>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionsChanged {
    pub doc: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccessChanged {
    pub doc: String,
    pub role: Option<Role>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::de::DeserializeOwned;
    use serde_json::Value;

    /// The contract's examples, read from the file next to the protocol.
    fn examples() -> Value {
        let text = include_str!("../api/examples.json");
        serde_json::from_str(text).expect("examples.json is JSON")
    }

    /// Whole numbers written as `20.0` and as `20` are the same number.
    fn canonical(value: Value) -> Value {
        match value {
            Value::Number(n) => match n.as_f64() {
                Some(f) if f.fract() == 0.0 && f.abs() < 1e15 => Value::from(f as i64),
                _ => Value::Number(n),
            },
            Value::Array(items) => Value::Array(items.into_iter().map(canonical).collect()),
            Value::Object(map) => {
                Value::Object(map.into_iter().map(|(k, v)| (k, canonical(v))).collect())
            }
            other => other,
        }
    }

    /// Parse `value` as `T` and write it back: the same JSON must come out.
    fn round_trip<T: DeserializeOwned + Serialize>(what: &str, value: &Value) {
        let typed: T = serde_json::from_value(value.clone())
            .unwrap_or_else(|error| panic!("{what} does not parse: {error}\n{value}"));
        let back = serde_json::to_value(&typed).expect("serializes");
        assert_eq!(
            canonical(back),
            canonical(value.clone()),
            "{what} does not write back the same"
        );
    }

    fn pair<P: DeserializeOwned + Serialize, R: DeserializeOwned + Serialize>(
        methods: &Value,
        name: &str,
    ) {
        let example = methods
            .get(name)
            .unwrap_or_else(|| panic!("no example for {name}"));
        round_trip::<P>(&format!("{name} params"), &example["params"]);
        round_trip::<R>(&format!("{name} result"), &example["result"]);
    }

    #[test]
    fn every_method_example_parses_and_writes_back() {
        let all = examples();
        let m = &all["methods"];
        pair::<HelloParams, HelloResult>(m, "session.hello");
        pair::<DocParam, JoinResult>(m, "session.join");
        pair::<Empty, Empty>(m, "session.leave");
        pair::<Where, Empty>(m, "session.presence");
        pair::<Empty, ListResult>(m, "doc.list");
        pair::<CreateParams, DocResult>(m, "doc.create");
        pair::<DocParam, DocResult>(m, "doc.get");
        pair::<RenameParams, Empty>(m, "doc.rename");
        pair::<InfoParams, InfoResult>(m, "workbook.info");
        pair::<CellsParams, CellsResult>(m, "sheet.cells");
        pair::<ApplyParams, SeqResult>(m, "op.apply");
        pair::<UndoParams, SeqResult>(m, "op.undo");
        pair::<UndoParams, SeqResult>(m, "op.redo");
        pair::<DocParam, VersionListResult>(m, "version.list");
        pair::<VersionCreateParams, VersionCreateResult>(m, "version.create");
        pair::<VersionRestoreParams, SeqResult>(m, "version.restore");
        pair::<HistoryParams, HistoryResult>(m, "history.list");
        pair::<Empty, MeResult>(m, "auth.me");
        pair::<SetupParams, AccountResult>(m, "auth.setup");
        pair::<LoginParams, AccountResult>(m, "auth.login");
        pair::<Empty, Empty>(m, "auth.logout");
        pair::<GuestParams, GuestResult>(m, "auth.guest");
        pair::<ChangePasswordParams, Empty>(m, "auth.change_password");
        pair::<UpdateProfileParams, AccountResult>(m, "auth.update_profile");
        pair::<Empty, AccountListResult>(m, "account.list");
        pair::<AccountCreateParams, AccountResult>(m, "account.create");
        pair::<AccountUpdateParams, AccountResult>(m, "account.update");
        pair::<SetPasswordParams, Empty>(m, "account.set_password");
        pair::<DocParam, ShareListResult>(m, "share.list");
        pair::<ShareAddParams, MemberResult>(m, "share.add");
        pair::<ShareRemoveParams, Empty>(m, "share.remove");
        pair::<LinkCreateParams, LinkResult>(m, "share.link_create");
        pair::<LinkUpdateParams, LinkResult>(m, "share.link_update");
        pair::<LinkRevokeParams, Empty>(m, "share.link_revoke");
        pair::<SecretParams, PeekResult>(m, "share.peek");
        pair::<SecretParams, DocResult>(m, "share.open");
        pair::<DocParam, TokenListResult>(m, "token.list");
        pair::<TokenCreateParams, TokenCreateResult>(m, "token.create");
        pair::<TokenRevokeParams, Empty>(m, "token.revoke");
        pair::<TextReadParams, TextReadResult>(m, "text.read");
        pair::<TextChangesParams, TextChangesResult>(m, "text.changes");
        pair::<crate::word::wire::WriterInfoParams, crate::word::wire::WriterInfoResult>(
            m,
            "writer.info",
        );
        pair::<crate::word::wire::WriterBlocksParams, crate::word::wire::WriterBlocksResult>(
            m,
            "writer.blocks",
        );
        pair::<crate::slides::wire::SlidesInfoParams, crate::slides::wire::SlidesInfoResult>(
            m,
            "slides.info",
        );
        pair::<crate::slides::wire::SlidesReadParams, crate::slides::wire::SlidesReadResult>(
            m,
            "slides.read",
        );
        // Nothing in the file is left without a type: a new method in the
        // examples must get a line above.
        assert_eq!(m.as_object().map(|o| o.len()), Some(45));
    }

    /// The examples that go by the document's kind.
    #[test]
    fn every_further_method_example_parses_and_writes_back() {
        let all = examples();
        let more = all["more_methods"].as_array().expect("more_methods");
        for example in more {
            let method = example["method"].as_str().expect("a method name");
            let (params, result) = (&example["params"], &example["result"]);
            match method {
                "session.join" => {
                    round_trip::<DocParam>(method, params);
                    round_trip::<JoinResult>(method, result);
                }
                "session.presence" => {
                    round_trip::<Where>(method, params);
                    round_trip::<Empty>(method, result);
                }
                "doc.create" => {
                    round_trip::<CreateParams>(method, params);
                    round_trip::<DocResult>(method, result);
                }
                "op.apply" => {
                    round_trip::<ApplyParams>(method, params);
                    round_trip::<SeqResult>(method, result);
                }
                "text.read" => {
                    round_trip::<TextReadParams>(method, params);
                    round_trip::<TextReadResult>(method, result);
                }
                "op.undo" => {
                    round_trip::<UndoParams>(method, params);
                    round_trip::<SeqResult>(method, result);
                }
                "writer.info" => {
                    round_trip::<crate::word::wire::WriterInfoParams>(method, params);
                    round_trip::<crate::word::wire::WriterInfoResult>(method, result);
                }
                "writer.blocks" => {
                    round_trip::<crate::word::wire::WriterBlocksParams>(method, params);
                    round_trip::<crate::word::wire::WriterBlocksResult>(method, result);
                }
                "slides.info" => {
                    round_trip::<crate::slides::wire::SlidesInfoParams>(method, params);
                    round_trip::<crate::slides::wire::SlidesInfoResult>(method, result);
                }
                "slides.read" => {
                    round_trip::<crate::slides::wire::SlidesReadParams>(method, params);
                    round_trip::<crate::slides::wire::SlidesReadResult>(method, result);
                }
                "history.list" => {
                    round_trip::<HistoryParams>(method, params);
                    round_trip::<HistoryResult>(method, result);
                }
                other => panic!("{other} has no type here"),
            }
        }
        assert_eq!(more.len(), 22);
    }

    #[test]
    fn every_op_example_parses_and_writes_back() {
        let all = examples();
        let ops = all["ops"].as_array().expect("ops");
        assert!(ops.len() >= 16);
        for op in ops {
            round_trip::<DocOp>("op", op);
            // An op is also what `op.applied` carries.
            round_trip::<AppliedOp>("applied op", op);
        }
    }

    #[test]
    fn every_notification_example_parses_and_writes_back() {
        let all = examples();
        let n = &all["notifications"];
        let each = |name: &str| {
            n[name]
                .as_array()
                .unwrap_or_else(|| panic!("no {name}"))
                .clone()
        };
        for value in each("op.applied") {
            round_trip::<OpApplied>("op.applied", &value);
        }
        for value in each("cells.updated") {
            round_trip::<CellsUpdated>("cells.updated", &value);
        }
        for value in each("presence.changed") {
            round_trip::<PresenceChanged>("presence.changed", &value);
        }
        for value in each("users.changed") {
            round_trip::<UsersChanged>("users.changed", &value);
        }
        for value in each("doc.renamed") {
            round_trip::<DocRenamed>("doc.renamed", &value);
        }
        for value in each("doc.reset") {
            round_trip::<DocReset>("doc.reset", &value);
        }
        for value in each("versions.changed") {
            round_trip::<VersionsChanged>("versions.changed", &value);
        }
        for value in each("access.changed") {
            round_trip::<AccessChanged>("access.changed", &value);
        }
        assert_eq!(n.as_object().map(|o| o.len()), Some(8));
    }

    #[test]
    fn an_absent_style_field_differs_from_a_null_one() {
        let patch: StylePatch =
            serde_json::from_str(r##"{"bold": true, "color": null}"##).expect("parses");
        assert_eq!(patch.bold, Some(Some(true)));
        assert_eq!(patch.color, Some(None));
        assert_eq!(patch.fill, None);
    }

    #[test]
    fn undo_and_redo_are_told_from_plain_ops() {
        let undo: AppliedOp = serde_json::from_str(r#"{"type":"undo","target_seq":3}"#).unwrap();
        assert_eq!(undo, AppliedOp::Undo { target_seq: 3 });
        let redo: AppliedOp = serde_json::from_str(r#"{"type":"redo","target_seq":3}"#).unwrap();
        assert_eq!(redo, AppliedOp::Redo { target_seq: 3 });
        let add: AppliedOp = serde_json::from_str(r#"{"type":"add_sheet"}"#).unwrap();
        assert_eq!(add, AppliedOp::Op(Op::AddSheet { name: None }));
    }
}
