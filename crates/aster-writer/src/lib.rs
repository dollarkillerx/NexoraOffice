//! The Writer document model.
//!
//! A [`Document`] is a body of [`Block`]s (paragraphs and tables) in reading
//! order, the sections that give its pages their size and margins, the
//! headers, footers and notes, and the style sheet and list definitions the
//! file came with.
//!
//! **What is resolved.** Everything needed to show the document is final in
//! the model: a paragraph's [`ParaProps`] and a run's [`RunLook`] already
//! hold what document defaults, styles, table styles, list levels and direct
//! formatting add up to; theme fonts and colours are worked out. The reader
//! does that. Nothing downstream walks style chains.
//!
//! **Units.** Lengths are in twips (a twentieth of a point, 1,440 per inch),
//! the unit of the file format; drawing sizes are in EMU (914,400 per inch,
//! 635 per twip); text sizes are in points.
//!
//! **Positions.** A paragraph's text is its runs' texts joined; an offset is
//! a byte offset into that. Everything that takes up a place in a line is in
//! that text: a tab is `\t`, a line break `\n`, and a picture, a page break
//! or a note reference is one U+FFFC ([`OBJECT`]). A [`Pos`] is a paragraph
//! (by its [`Path`]) and an offset.
//!
//! **Sharing.** Blocks are behind [`Arc`]s: cloning a document is cheap, an
//! edit copies only the blocks it changes ([`Arc::make_mut`]), and a block
//! that is the same `Arc` as before has not changed. Undo keeps earlier
//! documents; layout caches by block.
//!
//! **Where it came from.** Paragraphs, runs, tables and sections read from a
//! file carry a source: the byte range of their element in the part they
//! were read from, and for paragraphs and runs what they looked like. Saving
//! writes back, byte for byte, whatever is still as it was read
//! ([`Paragraph::is_as_read`], [`Run::is_as_read`]), and rewrites only the
//! rest. Things the model does not understand but must keep in place inside
//! a paragraph (bookmarks, comment ranges, field codes, deleted text of
//! tracked changes) are zero-width [`Inline::Marker`] runs.
//!
//! Simplifications in styles and lists: a style's parent can be any style of
//! its own kind (no cycles); a style with a list of its own keeps the
//! indents it had when the parent changes, and a list level without an
//! `ilvl` in the style is read by Word from the parent, which the model does
//! not follow. Linked styles are only those that name each other. A level
//! edit changes the whole definition, so every list made from it follows;
//! `w:lvlOverride` levels are not edited. Indents a style gives in characters
//! are final twips in the model (the size at read time), so a size change
//! does not move them. Table styles are definitions the reader keeps behind
//! [`TableStyles`]: a table can be given one and its six look switches can be
//! set (cells follow, except the sides a cell sets itself, see [`CellOwn`]),
//! but the definitions cannot be edited or made.
//!
//! Nothing here reads files; `aster-ooxml` turns DOCX packages into this
//! model. Nothing here knows about layout or the GUI toolkit either.

pub mod direction;
pub mod edit;
pub mod fields;
pub mod graphic;
mod hidden;
pub mod numbering;
pub mod table_style;
pub mod textbox;
pub mod track;
pub mod track_object;
pub mod track_table;

pub use direction::TextDir;
pub use fields::{ParaFields, RunFields, StyleEdit};
pub use graphic::Graphic;
pub use table_style::{CellOwn, TableLook, TableOwn, TableStyleSet, TableStyles};
pub use textbox::{ID_DEPTH, TextBoxSite, TextBoxText};
pub use track::{Annotation, Change, Comment, Deleted, ParaChanges, Reviewer, Thread};
pub use track_table::{
    CellChangeKind, CellMerge, CellTrack, CellValues, CellWas, GridWas, RowExWas, RowShape,
    RowTrack, RowWas, SectionWas, ShapeGroup, TableTrack, TableWas,
};

use std::ops::Range;
use std::sync::Arc;

/// Twips per point.
pub const TWIPS_PER_POINT: f64 = 20.0;
/// Twips per inch.
pub const TWIPS_PER_INCH: Twips = 1_440;
/// EMU per twip.
pub const EMU_PER_TWIP: i64 = 635;
/// Text size when nothing says otherwise (Word's own default is 10 points;
/// almost every file sets its own).
pub const DEFAULT_TEXT_POINTS: f32 = 10.0;
/// The text of a run that is one object in the line: a drawing, a page or
/// column break, a note reference.
pub const OBJECT: &str = "\u{FFFC}";

/// A length in twentieths of a point.
pub type Twips = i32;
/// Red, green, blue, alpha.
pub type Rgba = [u8; 4];

// ---------------------------------------------------------------------------
// Document
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Document {
    pub body: Story,
    /// The section the document ends with. Earlier sections end at the
    /// paragraph that carries them ([`Paragraph::section`]).
    pub last_section: Arc<Section>,
    /// Headers and footers; sections refer to them by index.
    pub marginals: Vec<Arc<Story>>,
    pub footnotes: Notes,
    pub endnotes: Notes,
    pub styles: Arc<StyleSheet>,
    /// The table styles, behind what the reader knows of them; empty for a
    /// document made here (see [`table_style`]).
    pub table_styles: TableStyleSet,
    pub numbering: Arc<Numbering>,
    pub settings: Settings,
    /// The comments of `word/comments.xml`; the text each is about is marked
    /// in the paragraphs by [`Annotation::CommentStart`] and
    /// [`Annotation::CommentEnd`] runs. Typing never changes them; they are
    /// added, changed and removed by [`edit::add_comment`],
    /// [`edit::set_comment_text`] and [`edit::delete_comment`], and saving
    /// writes only the comments that differ from the ones read.
    pub comments: Vec<Arc<Comment>>,
    /// Which comments are replies and which threads are resolved: an entry
    /// for each comment that is a reply or resolved, in the order of
    /// `comments`. See [`Document::thread`].
    pub threads: Vec<track::Thread>,
}

/// A flow of blocks: the body, a header or footer, the inside of a text
/// box.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Story {
    pub blocks: Vec<Block>,
    /// The part it was read from (`word/document.xml`, `word/header2.xml`);
    /// `None` for one made here. Source ranges of its blocks are byte ranges
    /// of that part as it was read.
    pub part: Option<Arc<str>>,
}

/// The footnotes or the endnotes.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Notes {
    /// Without the separator notes the file format keeps beside them.
    pub notes: Vec<Note>,
    pub part: Option<Arc<str>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    /// As the file numbers it; [`Inline::Footnote`] and [`Inline::Endnote`]
    /// refer to it.
    pub id: i32,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// Distance between the tab stops a paragraph has where it sets none.
    pub default_tab: Twips,
    /// Even pages take the sections' even headers and footers.
    pub even_and_odd_headers: bool,
    /// BCP 47, as the document defaults name them (`en-US`, `zh-CN`,
    /// `ja-JP`).
    pub language: Option<String>,
    pub east_asian_language: Option<String>,
    /// Squeeze the blank halves of full-width punctuation
    /// (`characterSpacingControl` is `compressPunctuation`).
    pub compress_punctuation: bool,
    /// Change tracking is on (`w:trackRevisions`): the editor records what
    /// the user types and deletes as tracked changes ([`track::Reviewer`],
    /// [`edit::record`]).
    pub track_changes: bool,
    /// The paragraph mark after a page break at the end of a paragraph goes
    /// to the next page with the text that follows (`splitPgBreakAndParaMark`
    /// of the compatibility settings; Word before 2013 wrote it). Without
    /// it the mark stays on the page of the break.
    pub split_page_break_and_mark: bool,
    /// How footnotes are numbered where a section does not say
    /// (`footnotePr` of the settings): decimal unless the file says
    /// otherwise.
    pub footnote_format: NumberFormat,
    /// The same for endnotes: lower-case roman (i, ii, iii) unless the file
    /// says otherwise, as Word does.
    pub endnote_format: NumberFormat,
    /// Mirror margins (`w:mirrorMargins`): on even pages the left and right
    /// margins change places, so that the gutter stays on the inside. For
    /// the whole document.
    pub mirror_margins: bool,
    /// The gutter is added to the top margin instead of the left one
    /// (`w:gutterAtTop`). For the whole document.
    pub gutter_at_top: bool,
    /// The first accent colour of the document's theme, where it has one:
    /// what a new shape is filled with.
    pub theme_accent1: Option<Rgba>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            default_tab: 720,
            even_and_odd_headers: false,
            language: None,
            east_asian_language: None,
            compress_punctuation: false,
            track_changes: false,
            split_page_break_and_mark: false,
            footnote_format: NumberFormat::Decimal,
            endnote_format: NumberFormat::LowerRoman,
            mirror_margins: false,
            gutter_at_top: false,
            theme_accent1: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Paragraph(Arc<Paragraph>),
    Table(Arc<Table>),
}

impl Block {
    pub fn paragraph(paragraph: Paragraph) -> Self {
        Block::Paragraph(Arc::new(paragraph))
    }

    pub fn table(table: Table) -> Self {
        Block::Table(Arc::new(table))
    }

    pub fn as_paragraph(&self) -> Option<&Paragraph> {
        match self {
            Block::Paragraph(paragraph) => Some(paragraph),
            Block::Table(_) => None,
        }
    }

    pub fn as_table(&self) -> Option<&Table> {
        match self {
            Block::Table(table) => Some(table),
            Block::Paragraph(_) => None,
        }
    }

    /// The same `Arc` as `other`: nothing in it has changed.
    pub fn is(&self, other: &Block) -> bool {
        match (self, other) {
            (Block::Paragraph(a), Block::Paragraph(b)) => Arc::ptr_eq(a, b),
            (Block::Table(a), Block::Table(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

// ---------------------------------------------------------------------------
// Positions
// ---------------------------------------------------------------------------

/// Which flow of blocks a path or a position is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum StoryId {
    /// The body of the document.
    #[default]
    Body,
    /// A header or footer: an index into [`Document::marginals`].
    Marginal(usize),
    /// A footnote, by [`Note::id`].
    Footnote(i32),
    /// An endnote, by [`Note::id`].
    Endnote(i32),
    /// The text of a text box, which is a story of its own: see
    /// [`TextBoxId`].
    TextBox(TextBoxId),
}

impl StoryId {
    /// The body, as against a note, a header or footer or a text box.
    pub fn is_body(&self) -> bool {
        matches!(self, StoryId::Body)
    }

    /// The text of a text box.
    pub fn is_text_box(&self) -> bool {
        matches!(self, StoryId::TextBox(_))
    }

    /// The story a text box is anchored in; any other story is its own.
    pub fn enclosing(&self) -> StoryId {
        match self {
            StoryId::TextBox(id) => id.host.story(),
            other => *other,
        }
    }

    /// A header or footer, or a text box in one: a story that is shown on
    /// every page that shows the header or footer.
    pub fn is_marginal(&self) -> bool {
        matches!(self.enclosing(), StoryId::Marginal(_))
    }
}

/// A story that can anchor text boxes: any but a text box itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TextBoxHost {
    Body,
    Marginal(usize),
    Footnote(i32),
    Endnote(i32),
}

impl TextBoxHost {
    /// The story it is.
    pub fn story(self) -> StoryId {
        match self {
            TextBoxHost::Body => StoryId::Body,
            TextBoxHost::Marginal(i) => StoryId::Marginal(i),
            TextBoxHost::Footnote(id) => StoryId::Footnote(id),
            TextBoxHost::Endnote(id) => StoryId::Endnote(id),
        }
    }

    /// The host a story is, `None` for a text box.
    pub fn of(story: StoryId) -> Option<TextBoxHost> {
        match story {
            StoryId::Body => Some(TextBoxHost::Body),
            StoryId::Marginal(i) => Some(TextBoxHost::Marginal(i)),
            StoryId::Footnote(id) => Some(TextBoxHost::Footnote(id)),
            StoryId::Endnote(id) => Some(TextBoxHost::Endnote(id)),
            StoryId::TextBox(_) => None,
        }
    }
}

/// Which text box: the `nth` (from 0) of the story `host` in reading order,
/// counting the text boxes anchored in that story's own paragraphs (tables
/// included) and not those inside other text boxes. A number is only good
/// for the document it was made for: removing a text box that comes
/// earlier in the same story renumbers the ones after it (undo restores
/// the numbers with the document).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TextBoxId {
    pub host: TextBoxHost,
    pub nth: u32,
}

/// Which paragraph (or table) of a story. In the body (the default),
/// `[b]` is body block `b`; `[b, r, c, k]` is block `k` of cell `c` of row
/// `r` of the table that is body block `b`; three more steps for each
/// further table inside. The same holds in any other story, whose blocks
/// are numbered the same way. Compared story first, then step by step, so
/// that paths of one story are in reading order.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Path {
    pub story: StoryId,
    pub steps: Vec<u32>,
}

impl From<Vec<u32>> for Path {
    /// The path of the body with these steps.
    fn from(steps: Vec<u32>) -> Self {
        Path {
            story: StoryId::Body,
            steps,
        }
    }
}

impl Path {
    /// Block `block` of the body.
    pub fn body(block: usize) -> Self {
        Path {
            story: StoryId::Body,
            steps: vec![block as u32],
        }
    }

    /// Block `block` of `story`.
    pub fn in_story(story: StoryId, block: usize) -> Self {
        Path {
            story,
            steps: vec![block as u32],
        }
    }

    /// The path made of `steps` in the same story as `self`.
    pub fn with_steps(&self, steps: Vec<u32>) -> Self {
        Path {
            story: self.story,
            steps,
        }
    }

    /// Block `block` of cell `cell` of row `row` of the table at `self`.
    pub fn cell_block(&self, row: usize, cell: usize, block: usize) -> Self {
        let mut steps = self.steps.clone();
        steps.extend([row as u32, cell as u32, block as u32]);
        self.with_steps(steps)
    }

    /// Inside a table: the path of the innermost table and the row, cell
    /// and block within it.
    pub fn in_cell(&self) -> Option<(Path, usize, usize, usize)> {
        let n = self.steps.len();
        (n >= 4).then(|| {
            (
                self.with_steps(self.steps[..n - 3].to_vec()),
                self.steps[n - 3] as usize,
                self.steps[n - 2] as usize,
                self.steps[n - 1] as usize,
            )
        })
    }

    /// The block of its story it is in or under.
    pub fn top(&self) -> usize {
        self.steps.first().map_or(0, |step| *step as usize)
    }
}

/// A place in a story's text: a paragraph and a byte offset into its text.
/// Ordered in reading order (paths of different stories are ordered by
/// story, which means nothing but keeps the order total).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Pos {
    pub path: Path,
    pub offset: usize,
}

impl Pos {
    pub fn new(path: Path, offset: usize) -> Self {
        Self { path, offset }
    }

    pub fn story(&self) -> StoryId {
        self.path.story
    }
}

fn block_at<'a>(blocks: &'a [Block], steps: &[u32]) -> Option<&'a Block> {
    let (first, rest) = steps.split_first()?;
    let block = blocks.get(*first as usize)?;
    if rest.is_empty() {
        return Some(block);
    }
    let [row, cell, rest @ ..] = rest else {
        return None;
    };
    let table = block.as_table()?;
    let cell = table.rows.get(*row as usize)?.cells.get(*cell as usize)?;
    block_at(&cell.blocks, rest)
}

fn block_at_mut<'a>(blocks: &'a mut [Block], steps: &[u32]) -> Option<&'a mut Block> {
    let (first, rest) = steps.split_first()?;
    let block = blocks.get_mut(*first as usize)?;
    if rest.is_empty() {
        return Some(block);
    }
    let [row, cell, rest @ ..] = rest else {
        return None;
    };
    let Block::Table(table) = block else {
        return None;
    };
    // Check before copying: a path that leads nowhere must not unshare.
    table.rows.get(*row as usize)?.cells.get(*cell as usize)?;
    let table = Arc::make_mut(table);
    let cell = &mut table.rows[*row as usize].cells[*cell as usize];
    block_at_mut(&mut cell.blocks, rest)
}

fn walk<'a>(
    blocks: &'a [Block],
    prefix: &mut Vec<u32>,
    visit: &mut dyn FnMut(&[u32], &'a Arc<Paragraph>),
) {
    for (index, block) in blocks.iter().enumerate() {
        prefix.push(index as u32);
        match block {
            Block::Paragraph(paragraph) => visit(prefix, paragraph),
            Block::Table(table) => {
                for (r, row) in table.rows.iter().enumerate() {
                    for (c, cell) in row.cells.iter().enumerate() {
                        prefix.extend([r as u32, c as u32]);
                        walk(&cell.blocks, prefix, visit);
                        prefix.truncate(prefix.len() - 2);
                    }
                }
            }
        }
        prefix.pop();
    }
}

/// Every paragraph under `blocks`, tables included, in reading order, with
/// its path from `blocks`.
pub fn paragraphs_of(blocks: &[Block]) -> Vec<(Path, &Arc<Paragraph>)> {
    let mut out = Vec::new();
    walk(blocks, &mut Vec::new(), &mut |path, paragraph| {
        out.push((Path::body(0).with_steps(path.to_vec()), paragraph));
    });
    out
}

impl Document {
    /// The blocks of `story`, if there is such a story.
    pub fn story_blocks(&self, story: StoryId) -> Option<&Vec<Block>> {
        match story {
            StoryId::Body => Some(&self.body.blocks),
            StoryId::Marginal(index) => self.marginals.get(index).map(|s| &s.blocks),
            StoryId::Footnote(id) => self
                .footnotes
                .notes
                .iter()
                .find(|n| n.id == id)
                .map(|n| &n.blocks),
            StoryId::Endnote(id) => self
                .endnotes
                .notes
                .iter()
                .find(|n| n.id == id)
                .map(|n| &n.blocks),
            StoryId::TextBox(_) => self.text_box(story).map(|t| &t.blocks),
        }
    }

    /// The same, to change. A header or footer shared with other documents
    /// of the undo history is copied first.
    pub fn story_blocks_mut(&mut self, story: StoryId) -> Option<&mut Vec<Block>> {
        match story {
            StoryId::Body => Some(&mut self.body.blocks),
            StoryId::Marginal(index) => self
                .marginals
                .get_mut(index)
                .map(|s| &mut Arc::make_mut(s).blocks),
            StoryId::Footnote(id) => self
                .footnotes
                .notes
                .iter_mut()
                .find(|n| n.id == id)
                .map(|n| &mut n.blocks),
            StoryId::Endnote(id) => self
                .endnotes
                .notes
                .iter_mut()
                .find(|n| n.id == id)
                .map(|n| &mut n.blocks),
            StoryId::TextBox(_) => self.text_box_mut(story).map(|t| &mut t.blocks),
        }
    }

    /// The block at `path` in its story.
    pub fn block(&self, path: &Path) -> Option<&Block> {
        block_at(self.story_blocks(path.story)?, &path.steps)
    }

    /// The paragraph at `path` in its story.
    pub fn paragraph(&self, path: &Path) -> Option<&Paragraph> {
        self.block(path)?.as_paragraph()
    }

    /// The paragraph at `path`, to change: it and the tables it is in are
    /// copied if they are shared.
    pub fn paragraph_mut(&mut self, path: &Path) -> Option<&mut Paragraph> {
        // Check before copying: a path that leads nowhere must not unshare
        // a header.
        self.block(path)?;
        match block_at_mut(self.story_blocks_mut(path.story)?, &path.steps)? {
            Block::Paragraph(paragraph) => Some(Arc::make_mut(paragraph)),
            Block::Table(_) => None,
        }
    }

    /// The block at `path`, to change.
    pub fn block_mut(&mut self, path: &Path) -> Option<&mut Block> {
        self.block(path)?;
        block_at_mut(self.story_blocks_mut(path.story)?, &path.steps)
    }

    /// The blocks `path`'s block is one of: its story's, or a table cell's.
    pub fn siblings(&self, path: &Path) -> Option<&[Block]> {
        match path.in_cell() {
            None => (path.steps.len() == 1)
                .then(|| self.story_blocks(path.story).map(|b| b.as_slice()))
                .flatten(),
            Some((table, row, cell, _)) => {
                let table = self.block(&table)?.as_table()?;
                Some(table.rows.get(row)?.cells.get(cell)?.blocks.as_slice())
            }
        }
    }

    /// The same, to change.
    pub fn siblings_mut(&mut self, path: &Path) -> Option<&mut Vec<Block>> {
        match path.in_cell() {
            None => {
                if path.steps.len() != 1 {
                    return None;
                }
                self.story_blocks(path.story)?;
                self.story_blocks_mut(path.story)
            }
            Some((table, row, cell, _)) => {
                self.block(&table)?
                    .as_table()?
                    .rows
                    .get(row)?
                    .cells
                    .get(cell)?;
                let Block::Table(table) = self.block_mut(&table)? else {
                    return None;
                };
                Some(&mut Arc::make_mut(table).rows[row].cells[cell].blocks)
            }
        }
    }

    /// Every paragraph of the body in reading order, those in tables too.
    pub fn paragraphs(&self) -> Vec<(Path, &Arc<Paragraph>)> {
        self.paragraphs_in(StoryId::Body)
    }

    /// The same for any story; empty for one that does not exist.
    pub fn paragraphs_in(&self, story: StoryId) -> Vec<(Path, &Arc<Paragraph>)> {
        let Some(blocks) = self.story_blocks(story) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        walk(blocks, &mut Vec::new(), &mut |path, paragraph| {
            out.push((
                Path {
                    story,
                    steps: path.to_vec(),
                },
                paragraph,
            ));
        });
        out
    }

    /// The first and the last place of a story.
    pub fn story_start(&self, story: StoryId) -> Option<Pos> {
        let paragraphs = self.paragraphs_in(story);
        let (path, _) = paragraphs.first()?;
        Some(Pos::new(path.clone(), 0))
    }

    pub fn story_end(&self, story: StoryId) -> Option<Pos> {
        let paragraphs = self.paragraphs_in(story);
        let (path, paragraph) = paragraphs.last()?;
        Some(Pos::new(path.clone(), paragraph.len()))
    }

    /// The first and the last place of the body.
    pub fn start(&self) -> Option<Pos> {
        let paragraphs = self.paragraphs();
        let (path, _) = paragraphs.first()?;
        Some(Pos::new(path.clone(), 0))
    }

    pub fn end(&self) -> Option<Pos> {
        let paragraphs = self.paragraphs();
        let (path, paragraph) = paragraphs.last()?;
        Some(Pos::new(path.clone(), paragraph.len()))
    }

    /// The body's text, one paragraph per line; table cells in reading
    /// order.
    pub fn plain_text(&self) -> String {
        self.paragraphs()
            .iter()
            .map(|(_, paragraph)| paragraph.text())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The text of everything a word count takes in, one paragraph per line:
    /// the body, then the footnotes, the endnotes and the text boxes (those of
    /// headers and footers are left out, like the headers and footers
    /// themselves). Objects (pictures, note references) are still in it as
    /// [`OBJECT`].
    pub fn plain_text_all(&self) -> String {
        let mut lines: Vec<String> = Vec::new();
        for story in self.all_stories() {
            let in_marginal = match story {
                StoryId::Marginal(_) => true,
                StoryId::TextBox(id) => matches!(id.host, TextBoxHost::Marginal(_)),
                _ => false,
            };
            if in_marginal {
                continue;
            }
            lines.extend(
                self.paragraphs_in(story)
                    .iter()
                    .map(|(_, paragraph)| paragraph.text()),
            );
        }
        lines.join("\n")
    }

    /// The place right after the reference mark of a note in the body, for
    /// going back from the note: `None` for a story that is not a note, or
    /// a note nothing in the body refers to.
    pub fn note_reference_end(&self, note: StoryId) -> Option<Pos> {
        let matches = |kind: &Inline| match (note, kind) {
            (StoryId::Footnote(id), Inline::Footnote(other)) => id == *other,
            (StoryId::Endnote(id), Inline::Endnote(other)) => id == *other,
            _ => false,
        };
        for (path, paragraph) in self.paragraphs_in(StoryId::Body) {
            let mut offset = 0;
            for run in &paragraph.runs {
                offset += run.text.len();
                if matches(&run.kind) {
                    return Some(Pos::new(path, offset));
                }
            }
        }
        None
    }

    /// The section each body block is in, in order: every earlier section
    /// ends at the paragraph that carries it, the last is
    /// [`Document::last_section`]. One entry per section, as the index of
    /// its last body block and the section; the last entry's index is the
    /// last block's (0 for an empty body).
    pub fn sections(&self) -> Vec<(usize, &Arc<Section>)> {
        let mut out = Vec::new();
        for (index, block) in self.body.blocks.iter().enumerate() {
            if let Some(section) = block.as_paragraph().and_then(|p| p.section.as_ref()) {
                out.push((index, section));
            }
        }
        out.push((self.body.blocks.len().saturating_sub(1), &self.last_section));
        out
    }

    /// Work out every paragraph's list label ([`Paragraph::label`]) from
    /// its list and the paragraphs before it. Call after reading and after
    /// any edit that adds, removes or moves paragraphs or changes a list.
    /// Paragraphs whose label does not change are left as the same `Arc`.
    pub fn renumber(&mut self) {
        numbering::renumber(self);
    }
}

// ---------------------------------------------------------------------------
// Paragraphs
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Paragraph {
    pub runs: Vec<Run>,
    pub props: ParaProps,
    /// What a run of this paragraph looks like when it has no formatting
    /// or character style of its own: document defaults, the table style
    /// where it is in a table, and the paragraph style.
    pub base: RunLook,
    /// The look of the paragraph mark: what text typed into the empty
    /// paragraph gets, and what gives an empty paragraph its height.
    pub mark: RunLook,
    /// Its list number or bullet, worked out by [`Document::renumber`].
    pub label: Option<Label>,
    /// This paragraph is the last of a section with these properties.
    pub section: Option<Arc<Section>>,
    /// Where it was read from; `None` for a paragraph made here.
    pub source: Option<Arc<ParaSource>>,
    /// Tracked changes of the paragraph itself: its mark inserted or
    /// deleted, or its formatting changed (its text's changes are on the
    /// runs).
    pub changes: ParaChanges,
    /// Bookmark markers ([`Annotation::BookmarkStart`] and
    /// [`Annotation::BookmarkEnd`]) the file has between blocks or between
    /// the rows and cells of a table, just before this paragraph (the first
    /// one of the block that follows them). They are outside the paragraph's
    /// element: the model lists them (`Document::bookmarks`, at the start of
    /// this paragraph) but no edit changes them and the saver leaves them in
    /// the file as they are.
    pub lead: Vec<Annotation>,
}

impl Paragraph {
    pub fn text(&self) -> String {
        self.runs.iter().map(|run| run.text.as_str()).collect()
    }

    /// Its length in bytes.
    pub fn len(&self) -> usize {
        self.runs.iter().map(|run| run.text.len()).sum()
    }

    /// No text and no objects; markers do not count.
    pub fn is_empty(&self) -> bool {
        self.runs.iter().all(|run| run.text.is_empty())
    }

    /// The run that has the byte at `offset` and the offset within it. At a
    /// boundary between runs it is the run that ends there (text typed
    /// there continues it), skipping markers; at 0 the first run.
    pub fn run_at(&self, offset: usize) -> Option<(usize, usize)> {
        let mut start = 0;
        let mut found = None;
        for (index, run) in self.runs.iter().enumerate() {
            let end = start + run.text.len();
            if run.text.is_empty() {
                continue;
            }
            if offset > start && offset <= end {
                return Some((index, offset - start));
            }
            if offset == start && found.is_none() {
                found = Some((index, 0));
            }
            start = end;
        }
        found
    }

    /// The look text typed at `offset` gets: that of the run it would
    /// continue, or the paragraph mark's in an empty paragraph.
    pub fn look_at(&self, offset: usize) -> &RunLook {
        match self.run_at(offset) {
            Some((index, _)) => &self.runs[index].look,
            None => &self.mark,
        }
    }

    /// Nothing that saving writes has changed since it was read: the same
    /// runs in the same order, each as read, and the same properties.
    /// False for a paragraph made here.
    pub fn is_as_read(&self) -> bool {
        let Some(source) = &self.source else {
            return false;
        };
        self.props == source.props
            && self.mark == source.mark
            && match (&self.section, &source.section) {
                (None, None) => true,
                (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a == b,
                _ => false,
            }
            && self.changes == source.changes
            && self.runs.len() == source.runs.len()
            && self.runs.iter().zip(&source.runs).all(|(run, read)| {
                run.source
                    .as_ref()
                    .is_some_and(|own| Arc::ptr_eq(own, read))
                    && run.is_as_read()
            })
    }

    /// The same paragraph with no memory of a file, for pasting into
    /// another document.
    pub fn detached(&self) -> Paragraph {
        let mut copy = self.clone();
        copy.source = None;
        copy.section = None;
        copy.changes = ParaChanges::default();
        copy.lead.clear();
        copy.runs.retain(|run| !matches!(run.kind, Inline::Marker));
        for run in &mut copy.runs {
            run.source = None;
            // Pasted text is not tracked as inserted.
            run.annotation = None;
        }
        copy
    }
}

/// A paragraph as read.
#[derive(Clone, Debug, PartialEq)]
pub struct ParaSource {
    /// The `<w:p>` element, in the bytes of its story's part.
    pub range: Range<usize>,
    /// Its runs as read, in order.
    pub runs: Vec<Arc<RunSource>>,
    pub props: ParaProps,
    pub mark: RunLook,
    pub section: Option<Arc<Section>>,
    pub changes: ParaChanges,
    /// The fields the paragraph's own `pPr` set (what a style change must
    /// leave as it is).
    pub direct: ParaFields,
    /// The fields the paragraph mark's own `rPr` set.
    pub mark_direct: RunFields,
    /// The character style of the paragraph mark (its `rStyle`).
    pub mark_style: Option<Arc<str>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
    /// Both edges, the last line left.
    Justify,
    /// Both edges, the last line too.
    Distribute,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LineSpacing {
    /// A multiple of the line's natural height: 1.0 is single.
    Multiple(f32),
    /// The natural height, but no less than this.
    AtLeast(Twips),
    Exactly(Twips),
}

impl Default for LineSpacing {
    fn default() -> Self {
        LineSpacing::Multiple(1.0)
    }
}

/// A paragraph's formatting, final.
#[derive(Clone, Debug, PartialEq)]
pub struct ParaProps {
    /// The paragraph style's id.
    pub style: Option<Arc<str>>,
    pub align: Align,
    /// From the margins to the text. The first line starts `first_line`
    /// further in; negative for a hanging indent.
    pub indent_left: Twips,
    pub indent_right: Twips,
    pub first_line: Twips,
    pub space_before: Twips,
    pub space_after: Twips,
    /// The space before is "automatic" (`beforeAutospacing`, what HTML
    /// paragraphs have): `space_before` then holds the 14 points Word
    /// shows, and the layout decides where it applies.
    pub space_before_auto: bool,
    /// The same for the space after.
    pub space_after_auto: bool,
    pub line: LineSpacing,
    /// No space between this paragraph and a neighbour of the same style.
    pub contextual_spacing: bool,
    /// Stay on the page of the next paragraph.
    pub keep_next: bool,
    /// All lines on one page.
    pub keep_lines: bool,
    pub page_break_before: bool,
    /// Never leave one line alone at the top or the bottom of a page.
    pub widow_control: bool,
    /// 0 for the top level of the outline (Heading 1), up to 8; `None` for
    /// body text.
    pub outline_level: Option<u8>,
    pub list: Option<ListRef>,
    /// Sorted by position.
    pub tabs: Vec<TabStop>,
    /// Left, top, right, bottom.
    pub borders: [Option<Border>; 4],
    /// Between this paragraph and a neighbour with the same borders.
    pub border_between: Option<Border>,
    /// The background.
    pub shading: Option<Rgba>,
    /// Lines keep to the section's grid, where it has one.
    pub snap_to_grid: bool,
}

impl Default for ParaProps {
    fn default() -> Self {
        Self {
            style: None,
            align: Align::Left,
            indent_left: 0,
            indent_right: 0,
            first_line: 0,
            space_before: 0,
            space_after: 0,
            space_before_auto: false,
            space_after_auto: false,
            line: LineSpacing::default(),
            contextual_spacing: false,
            keep_next: false,
            keep_lines: false,
            page_break_before: false,
            widow_control: true,
            outline_level: None,
            list: None,
            tabs: Vec::new(),
            borders: [None; 4],
            border_between: None,
            shading: None,
            snap_to_grid: true,
        }
    }
}

/// Which list a paragraph is an item of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListRef {
    /// [`List::id`].
    pub list: u32,
    /// 0 to 8.
    pub level: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabStop {
    /// From the left margin (not from the indent).
    pub position: Twips,
    pub align: TabAlign,
    pub leader: TabLeader,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TabAlign {
    #[default]
    Left,
    Center,
    Right,
    Decimal,
    /// Draws a vertical bar and takes no text.
    Bar,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TabLeader {
    #[default]
    None,
    Dots,
    Hyphens,
    Underscore,
    MiddleDots,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Border {
    pub style: BorderStyle,
    /// Points.
    pub width: f32,
    /// `None` for automatic: the text colour.
    pub color: Option<Rgba>,
    /// Between the border and what it surrounds, points.
    pub space: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BorderStyle {
    #[default]
    Single,
    Double,
    Dotted,
    Dashed,
    DotDash,
    Wave,
    /// Thick, triple and the decorative ones; drawn as a single line.
    Other,
}

/// A list number or bullet as it shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Label {
    /// `1.`, `(a)`, `•`, `第一章`.
    pub text: String,
    pub look: RunLook,
    pub suffix: Suffix,
    pub align: Align,
}

/// What follows a list label.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Suffix {
    /// A tab to the paragraph's left indent (or the next tab stop).
    #[default]
    Tab,
    Space,
    Nothing,
}

// ---------------------------------------------------------------------------
// Runs
// ---------------------------------------------------------------------------

/// A stretch of a paragraph with one look, or one thing in the line.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Run {
    /// What it adds to the paragraph's text; see [`Inline`] for what each
    /// kind holds here.
    pub text: String,
    pub kind: Inline,
    pub look: RunLook,
    /// The character style's id.
    pub style: Option<Arc<str>>,
    pub link: Option<Arc<Link>>,
    /// Where it was read from; `None` for a run made here.
    pub source: Option<Arc<RunSource>>,
    /// What the run is besides text: inside a tracked insertion, the place
    /// of a tracked deletion, an end of a comment's range. `None` for
    /// ordinary text.
    pub annotation: Option<Annotation>,
    /// The formatting the run had before a tracked change of it
    /// (`w:rPrChange`), to put back when the change is rejected. Not part
    /// of what saving compares a run with.
    pub was: Option<Arc<track::RunWas>>,
}

impl Run {
    pub fn text(text: impl Into<String>, look: RunLook) -> Self {
        Self {
            text: text.into(),
            kind: Inline::Text,
            look,
            style: None,
            link: None,
            source: None,
            annotation: None,
            was: None,
        }
    }

    /// One thing in the line that is not text, with the text its kind
    /// stands for. A page number or a ruby starts empty: give it the text
    /// it shows.
    pub fn object(kind: Inline, look: RunLook) -> Self {
        let text = match &kind {
            Inline::Text | Inline::PageNumber(_) | Inline::Ruby(_) => String::new(),
            Inline::Tab => "\t".to_owned(),
            Inline::Break(Break::Line) => "\n".to_owned(),
            Inline::Marker => String::new(),
            Inline::Break(_) | Inline::Drawing(_) | Inline::Footnote(_) | Inline::Endnote(_) => {
                OBJECT.to_owned()
            }
        };
        Self {
            text,
            kind,
            look,
            style: None,
            link: None,
            source: None,
            annotation: None,
            was: None,
        }
    }

    /// Text that typing can be added to and that can be split. Everything
    /// else is taken or left whole.
    pub fn is_text(&self) -> bool {
        matches!(self.kind, Inline::Text)
    }

    /// Nothing that saving writes has changed since it was read. False for
    /// a run made here.
    pub fn is_as_read(&self) -> bool {
        self.source.as_ref().is_some_and(|source| {
            self.text == source.text
                && self.look == source.look
                && self.style == source.style
                && match (&self.link, &source.link) {
                    (None, None) => true,
                    (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a == b,
                    _ => false,
                }
                && self.annotation == source.annotation
        })
    }

    /// The same look, style, link and annotation, so that the two could be
    /// one run.
    pub fn same_look(&self, other: &Run) -> bool {
        self.look == other.look
            && self.style == other.style
            && self.link == other.link
            && self.annotation == other.annotation
            && self.was == other.was
    }
}

/// What a run is.
#[derive(Clone, Debug, PartialEq, Default)]
pub enum Inline {
    /// Its text, without tabs or line breaks.
    #[default]
    Text,
    /// `\t`.
    Tab,
    /// `\n` for a line break, [`OBJECT`] for a page or column break.
    Break(Break),
    /// A picture, text box or other graphic, in the line or anchored at
    /// this place. [`OBJECT`].
    Drawing(Arc<Drawing>),
    /// A reference to [`Note::id`] in the footnotes or endnotes; the number
    /// that shows is worked out in layout. [`OBJECT`].
    Footnote(i32),
    Endnote(i32),
    /// A page-number field. Its text is the result the file had; layout
    /// shows the real number. Taken or left whole.
    PageNumber(PageField),
    /// Text with its reading above it (furigana, pinyin). Its text is the
    /// base text. Taken or left whole.
    Ruby(Arc<Ruby>),
    /// Something kept in place that shows nothing and takes no room: a
    /// bookmark, a field's code, the end of a comment's range, deleted text
    /// of a tracked change (see [`Run::annotation`]). Its text is empty. Edits never remove a marker except with
    /// the whole document content around it; when paragraphs are joined
    /// their markers stay.
    Marker,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Break {
    Line,
    Page,
    Column,
}

/// The reading shown above a run's text.
#[derive(Clone, Debug, PartialEq)]
pub struct Ruby {
    pub text: String,
    /// Points.
    pub size: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageField {
    /// The number of the page it is on.
    Page,
    /// Pages in the document.
    PageCount,
    /// Pages in the section.
    SectionPages,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    /// A URL, or `#name` for a bookmark in the document.
    pub target: String,
    pub tooltip: Option<String>,
}

/// A run as read.
#[derive(Clone, Debug, PartialEq)]
pub struct RunSource {
    /// What the run was made from, in the bytes of its story's part: a
    /// whole `<w:r>` when the run is all of it, or the one child of a
    /// `<w:r>` (a `<w:t>`, a `<w:tab/>`, a `<w:drawing>`) when the `<w:r>`
    /// became several runs; for a marker, the element or elements kept.
    pub range: Range<usize>,
    /// The enclosing `<w:r>` where `range` is one of its children.
    pub parent: Option<Range<usize>>,
    pub text: String,
    pub look: RunLook,
    pub style: Option<Arc<str>>,
    pub link: Option<Arc<Link>>,
    pub annotation: Option<Annotation>,
    /// The fields the run's own `rPr` set.
    pub direct: RunFields,
}

/// How text looks, final.
#[derive(Clone, Debug, PartialEq)]
pub struct RunLook {
    /// Typefaces for Latin and for East Asian text, as the file names them
    /// (theme fonts already looked up).
    pub font: Option<Arc<str>>,
    pub east_asian_font: Option<Arc<str>>,
    /// Points.
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: Option<Underline>,
    pub strike: bool,
    pub double_strike: bool,
    /// `None` for automatic: black, or white on a dark background.
    pub color: Option<Rgba>,
    /// The highlighter pen.
    pub highlight: Option<Rgba>,
    /// Character shading.
    pub shading: Option<Rgba>,
    pub position: VertAlign,
    pub caps: bool,
    pub small_caps: bool,
    /// Hidden text: not shown, takes no room.
    pub hidden: bool,
    /// Added between characters; negative to tighten.
    pub spacing: Twips,
    /// Horizontal stretch, 1.0 for none.
    pub scale: f32,
    /// Raised above the baseline, points; negative for lowered.
    pub raise: f32,
}

impl Default for RunLook {
    fn default() -> Self {
        Self {
            font: None,
            east_asian_font: None,
            size: DEFAULT_TEXT_POINTS,
            bold: false,
            italic: false,
            underline: None,
            strike: false,
            double_strike: false,
            color: None,
            highlight: None,
            shading: None,
            position: VertAlign::Baseline,
            caps: false,
            small_caps: false,
            hidden: false,
            spacing: 0,
            scale: 1.0,
            raise: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum VertAlign {
    #[default]
    Baseline,
    Superscript,
    Subscript,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Underline {
    pub style: UnderlineStyle,
    /// `None` for the text's colour.
    pub color: Option<Rgba>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum UnderlineStyle {
    #[default]
    Single,
    Double,
    Thick,
    Dotted,
    Dashed,
    Wave,
    /// Under words only.
    Words,
}

/// Changes to a look: what is `Some` is set, the rest is left. What a
/// toolbar command applies to a selection, and what a list level adds to
/// its label.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct RunPatch {
    pub font: Option<Option<Arc<str>>>,
    pub east_asian_font: Option<Option<Arc<str>>>,
    pub size: Option<f32>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<Option<Underline>>,
    pub strike: Option<bool>,
    pub color: Option<Option<Rgba>>,
    pub highlight: Option<Option<Rgba>>,
    pub position: Option<VertAlign>,
    /// Set or clear one of the two scripts without touching the other:
    /// `Some(false)` clears it only where the text has it.
    pub superscript: Option<bool>,
    pub subscript: Option<bool>,
    /// Setting double strikethrough clears the single one and the other way
    /// round; clearing either clears both (what the toolbar's strikethrough
    /// button does).
    pub double_strike: Option<bool>,
    pub caps: Option<bool>,
    pub small_caps: Option<bool>,
    pub hidden: Option<bool>,
    /// Added between characters, twips (negative to tighten).
    pub spacing: Option<Twips>,
    /// Raised above the baseline, points (negative for lowered).
    pub raise: Option<f32>,
}

impl RunPatch {
    pub fn apply(&self, look: &mut RunLook) {
        if let Some(font) = &self.font {
            look.font = font.clone();
        }
        if let Some(font) = &self.east_asian_font {
            look.east_asian_font = font.clone();
        }
        if let Some(size) = self.size {
            look.size = size;
        }
        if let Some(bold) = self.bold {
            look.bold = bold;
        }
        if let Some(italic) = self.italic {
            look.italic = italic;
        }
        if let Some(underline) = self.underline {
            look.underline = underline;
        }
        if let Some(strike) = self.strike {
            look.strike = strike;
            look.double_strike = false;
        }
        if let Some(double) = self.double_strike {
            look.double_strike = double;
            look.strike = false;
        }
        if let Some(color) = self.color {
            look.color = color;
        }
        if let Some(highlight) = self.highlight {
            look.highlight = highlight;
        }
        if let Some(position) = self.position {
            look.position = position;
        }
        if self.superscript == Some(false) && look.position == VertAlign::Superscript {
            look.position = VertAlign::Baseline;
        }
        if self.subscript == Some(false) && look.position == VertAlign::Subscript {
            look.position = VertAlign::Baseline;
        }
        if self.superscript == Some(true) {
            look.position = VertAlign::Superscript;
        } else if self.subscript == Some(true) {
            look.position = VertAlign::Subscript;
        }
        if let Some(caps) = self.caps {
            look.caps = caps;
        }
        if let Some(small_caps) = self.small_caps {
            look.small_caps = small_caps;
        }
        if let Some(hidden) = self.hidden {
            look.hidden = hidden;
        }
        if let Some(spacing) = self.spacing {
            look.spacing = spacing;
        }
        if let Some(raise) = self.raise {
            look.raise = raise;
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == RunPatch::default()
    }
}

// ---------------------------------------------------------------------------
// Drawings
// ---------------------------------------------------------------------------

/// A graphic: in the line like a big character, or floating, anchored at
/// its run's place.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawing {
    /// Width and height, EMU.
    pub size: (i64, i64),
    pub content: DrawingContent,
    /// `None` when it sits in the line.
    pub float: Option<Float>,
    /// Its description for screen readers.
    pub alt: Option<String>,
    /// Read from the old VML form (`w:pict`, `w:object`) of a file, which
    /// the saver does not write back: a change to its size, place, wrap or
    /// crop would be lost, so the edit operations that change those refuse
    /// it (see `edit::drawing_editable`).
    pub vml: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DrawingContent {
    Picture(Picture),
    TextBox(TextBox),
    /// A shape, group, canvas, chart or diagram that is drawn from the
    /// model (see [`graphic`]); the file's bytes are kept as they are.
    Graphic(Graphic),
    /// Something this version does not draw, kept in the file: what it is
    /// (`chart`, `shape`, `diagram`, `object`), for a placeholder.
    Other(String),
}

/// A picture: the file's own bytes (PNG, JPEG or another format), decoded
/// when drawn, and how much is cropped off each side.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub image: Arc<[u8]>,
    /// Shares of the picture cut off the left, top, right and bottom.
    pub crop: [f64; 4],
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextBox {
    /// In the same part as the paragraph that anchors it.
    pub blocks: Vec<Block>,
    pub fill: Option<Rgba>,
    pub line: Option<Border>,
    /// Left, top, right, bottom, EMU.
    pub insets: [i64; 4],
    /// The box is as tall as its text needs (`a:spAutoFit` in `wps:bodyPr`):
    /// the layout makes it so, whatever height [`Drawing::size`] says, and
    /// the width stays. Without it the box keeps its height and cuts off
    /// text that does not fit.
    pub autofit: bool,
    /// How the box is drawn when the file says more than a rectangle with
    /// a fill and a line (another outline, a dashed line); `None` is the
    /// plain rectangle of `fill` and `line`.
    pub shape: Option<Arc<graphic::BoxShape>>,
    /// The way the text runs in the box (`vert` of `wps:bodyPr`, or the VML
    /// style's `layout-flow`).
    pub direction: TextDir,
}

/// Where a floating drawing goes and how text gets out of its way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Float {
    pub x: FloatAxis,
    pub y: FloatAxis,
    pub wrap: Wrap,
    /// Which sides of it text goes on (`wrapText`); only square and tight
    /// wraps have one.
    pub wrap_text: WrapText,
    /// Drawn under the text rather than over it.
    pub behind: bool,
    /// Kept clear around it: left, top, right, bottom, EMU.
    pub distance: [i64; 4],
    /// The outline text follows for a tight or through wrap
    /// (`wp:wrapPolygon`); `None` keeps the whole rectangle clear.
    pub polygon: Option<WrapPolygon>,
}

/// The most points a [`WrapPolygon`] keeps.
pub const WRAP_POLYGON_POINTS: usize = 96;

/// The largest coordinate of a [`WrapPolygon`] point: twice the size of the
/// picture (Word lets an outline reach a little outside it).
pub const WRAP_POLYGON_MAX: u16 = 43_200;

/// The outline of a tight or through wrap: a closed polygon whose points
/// are in 1/21600 of the drawing's width (x) and height (y), from its
/// top-left corner. At most [`WRAP_POLYGON_POINTS`] points, coordinates
/// clamped to `0..=`[`WRAP_POLYGON_MAX`]; it stays `Copy` so a [`Float`]
/// does.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct WrapPolygon {
    len: u8,
    /// The wrap is `wp:wrapThrough`, not `wp:wrapTight`: text goes into the
    /// open places inside the outline too.
    through: bool,
    points: [(u16, u16); WRAP_POLYGON_POINTS],
}

impl WrapPolygon {
    /// The polygon through `points`; `None` for fewer than three or more
    /// than [`WRAP_POLYGON_POINTS`] of them (a damaged or oversized outline
    /// is not used: the rectangle is kept clear instead).
    pub fn new(points: &[(i64, i64)]) -> Option<Self> {
        if points.len() < 3 || points.len() > WRAP_POLYGON_POINTS {
            return None;
        }
        let clamp = |v: i64| v.clamp(0, i64::from(WRAP_POLYGON_MAX)) as u16;
        let mut out = [(0, 0); WRAP_POLYGON_POINTS];
        for (slot, (x, y)) in out.iter_mut().zip(points) {
            *slot = (clamp(*x), clamp(*y));
        }
        Some(Self {
            len: points.len() as u8,
            through: false,
            points: out,
        })
    }

    pub fn points(&self) -> &[(u16, u16)] {
        &self.points[..usize::from(self.len)]
    }

    /// The polygon of a through wrap (`wp:wrapThrough`) when `through`.
    pub fn with_through(mut self, through: bool) -> Self {
        self.through = through;
        self
    }

    /// The wrap is a through wrap: text fills the open places inside the
    /// outline, where a tight wrap keeps them clear.
    pub fn is_through(&self) -> bool {
        self.through
    }
}

impl std::fmt::Debug for WrapPolygon {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("WrapPolygon").field(&self.points()).finish()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FloatAxis {
    pub from: FloatFrom,
    pub at: FloatAt,
}

/// What a floating drawing's position is measured from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FloatFrom {
    Page,
    Margin,
    Column,
    /// Horizontally the character, vertically the line it is anchored in.
    Text,
    /// Vertically: the top of the anchoring paragraph.
    Paragraph,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FloatAt {
    /// EMU from the reference's left or top.
    Offset(i64),
    /// Left or top.
    Start,
    Center,
    /// Right or bottom.
    End,
}

/// Which sides of a floating drawing text flows on (`wrapText` of
/// `wp:wrapSquare`, `wp:wrapTight` and `wp:wrapThrough`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum WrapText {
    /// Both sides, where each has room.
    #[default]
    BothSides,
    /// Only to the left of the drawing.
    Left,
    /// Only to the right of the drawing.
    Right,
    /// Only on the wider side.
    Largest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Wrap {
    /// Text runs over or under it.
    None,
    #[default]
    Square,
    Tight,
    /// Text above and below only.
    TopAndBottom,
}

// ---------------------------------------------------------------------------
// Tables
// ---------------------------------------------------------------------------

/// A table as the file has it: a grid of column widths and rows of cells.
/// A cell covers [`Cell::span`] grid columns; a row's spans, with the
/// columns it skips before and after, add up to the grid. Cells merged
/// downwards are separate cells marked [`VMerge`].
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Table {
    pub columns: Vec<Twips>,
    pub rows: Vec<Row>,
    pub props: TableProps,
    /// The `<w:tbl>` element, in the bytes of its story's part.
    pub source: Option<Range<usize>>,
    /// Tracked changes of the table's properties and grid.
    pub track: TableTrack,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TableProps {
    pub style: Option<Arc<str>>,
    /// Left, centre or right between the margins.
    pub align: Align,
    /// From the left margin to the table's edge.
    pub indent: Twips,
    /// What cells have inside their borders unless they set their own:
    /// left, top, right, bottom.
    pub cell_margins: [Twips; 4],
    /// Column widths are as given; otherwise Word may widen columns to fit
    /// their content.
    pub fixed_layout: bool,
    /// Which parts of the table style the table asks for.
    pub look: TableLook,
    /// What the table sets itself over its style: its lines and the margins
    /// of its cells.
    pub own: TableOwn,
}

impl Default for TableProps {
    fn default() -> Self {
        Self {
            style: None,
            align: Align::Left,
            indent: 0,
            // Word's defaults: 0.08 inch left and right.
            cell_margins: [115, 0, 115, 0],
            fixed_layout: false,
            look: TableLook::default(),
            own: TableOwn::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Row {
    pub cells: Vec<Cell>,
    pub height: RowHeight,
    /// Repeated at the top of every page the table continues on.
    pub header: bool,
    /// Not to be split between pages.
    pub cant_split: bool,
    /// Grid columns left empty before the first and after the last cell.
    pub grid_before: u32,
    pub grid_after: u32,
    /// The row was inserted with change tracking on (`w:ins` in `w:trPr`):
    /// rejecting the change removes the row.
    pub inserted: Option<Arc<track::Change>>,
    /// The row was deleted with change tracking on (`w:del` in `w:trPr`):
    /// accepting the change removes the row. Its text is deleted text.
    pub deleted: Option<Arc<track::Change>>,
    /// Tracked changes of the row's properties.
    pub track: RowTrack,
    /// The `<w:tr>` element.
    pub source: Option<Range<usize>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RowHeight {
    /// As high as its content.
    #[default]
    Auto,
    AtLeast(Twips),
    Exactly(Twips),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    /// At least one paragraph.
    pub blocks: Vec<Block>,
    /// Grid columns it covers, at least 1.
    pub span: u32,
    pub merge: VMerge,
    /// Left, top, right, bottom; final: what the table style, the table's
    /// borders (its inside lines too) and the cell's own add up to.
    pub borders: [Option<Border>; 4],
    pub shading: Option<Rgba>,
    /// Left, top, right, bottom, final.
    pub margins: [Twips; 4],
    pub align: CellAlign,
    /// What the table style gives the paragraphs of this cell below their
    /// own paragraph style; `None` for nothing (the document defaults).
    /// Style changes in the cell need it to give the same result the reader
    /// would.
    pub layer: Option<Arc<CellLayer>>,
    /// Which of the values above the cell sets itself (see [`CellOwn`]).
    pub own: CellOwn,
    /// Tracked changes of the cell.
    pub track: CellTrack,
    /// The `<w:tc>` element.
    pub source: Option<Range<usize>>,
    /// The way the text runs in the cell (`w:textDirection`).
    pub direction: TextDir,
}

/// The layer a table style adds between the document defaults and a
/// paragraph's own style, for the cell it is on (its position in the table
/// decides which conditional formats of the style apply). Both are final:
/// document defaults with what the table style sets on top, so what the
/// style does not set is what the defaults have.
#[derive(Clone, Debug, PartialEq)]
pub struct CellLayer {
    pub run: RunLook,
    pub para: ParaProps,
}

impl Default for Cell {
    fn default() -> Self {
        Self {
            blocks: Vec::new(),
            span: 1,
            merge: VMerge::None,
            borders: [None; 4],
            shading: None,
            margins: [115, 0, 115, 0],
            align: CellAlign::Top,
            layer: None,
            own: CellOwn::default(),
            track: CellTrack::default(),
            source: None,
            direction: TextDir::Horizontal,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum VMerge {
    #[default]
    None,
    /// The first of cells merged downwards: it has the content.
    Start,
    /// Covered by the cell above.
    Continue,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CellAlign {
    #[default]
    Top,
    Center,
    Bottom,
}

// ---------------------------------------------------------------------------
// Sections
// ---------------------------------------------------------------------------

/// The pages of one stretch of the document.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    /// Page width and height.
    pub page: (Twips, Twips),
    pub margins: Margins,
    pub columns: Columns,
    pub start: SectionStart,
    /// Indexes into [`Document::marginals`]. A section that names none
    /// already has the previous section's here.
    pub headers: Marginals,
    pub footers: Marginals,
    /// The first page takes the `first` header and footer.
    pub title_page: bool,
    /// Page numbers restart at this number.
    pub page_number_start: Option<u32>,
    pub page_number_format: NumberFormat,
    pub grid: Option<DocGrid>,
    /// Where the text sits on a page it does not fill.
    pub vertical_align: CellAlign,
    /// The file asks for text that runs down or up (`w:textDirection` of
    /// the section, any value but the horizontal ones).
    pub vertical_text: bool,
    /// The way the lines of the section run: for `tbRl` and `tbRlV` down
    /// the page and stacked from the right to the left, for `btLr` up the
    /// page and stacked from the left to the right. Horizontal for
    /// sections whose text runs left to right (`lrTb`, `lrTbV`) or that say
    /// nothing; `tbLrV` is read as up, the nearest the layout has.
    pub direction: TextDir,
    /// How the footnotes referred to in this section are numbered
    /// (`footnotePr` of the section); `None`: as
    /// [`Settings::footnote_format`] says.
    pub footnote_format: Option<NumberFormat>,
    /// The same for endnotes ([`Settings::endnote_format`]).
    pub endnote_format: Option<NumberFormat>,
    /// The properties before a tracked change of the section
    /// (`w:sectPrChange`).
    pub was: Option<Arc<SectionWas>>,
    /// The `<w:sectPr>` element, in the bytes of the main part.
    pub source: Option<Range<usize>>,
    /// The borders around the pages (`w:pgBorders`); read and drawn, never
    /// changed by a command, so the file's own element is kept as it is.
    pub page_borders: Option<PageBorders>,
}

/// The borders around the pages of a section.
#[derive(Clone, Debug, PartialEq)]
pub struct PageBorders {
    /// Left, top, right, bottom, in the model's order. A side the file does
    /// not draw as a line (none, or a decorative art border) is `None`.
    /// [`Border::space`] is the distance in points from the page's edge or
    /// from the text, as [`PageBorders::from_text`] says.
    pub sides: [Option<Border>; 4],
    /// Measured from the text's margins (`offsetFrom="text"`) rather than
    /// from the page's edge.
    pub from_text: bool,
    pub show: PageBorderShow,
}

/// On which pages of its section the page border is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PageBorderShow {
    #[default]
    AllPages,
    FirstPage,
    NotFirstPage,
}

impl Default for Section {
    /// A4 upright with one-inch margins.
    fn default() -> Self {
        Self {
            page: (11_906, 16_838),
            margins: Margins::default(),
            columns: Columns::default(),
            start: SectionStart::NextPage,
            headers: Marginals::default(),
            footers: Marginals::default(),
            title_page: false,
            page_number_start: None,
            page_number_format: NumberFormat::Decimal,
            grid: None,
            vertical_align: CellAlign::Top,
            vertical_text: false,
            direction: TextDir::Horizontal,
            footnote_format: None,
            endnote_format: None,
            was: None,
            source: None,
            page_borders: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Margins {
    pub top: Twips,
    pub right: Twips,
    pub bottom: Twips,
    pub left: Twips,
    /// From the page's edge to the header's top and the footer's bottom.
    pub header: Twips,
    pub footer: Twips,
    pub gutter: Twips,
}

impl Default for Margins {
    fn default() -> Self {
        Self {
            top: 1_440,
            right: 1_440,
            bottom: 1_440,
            left: 1_440,
            header: 720,
            footer: 720,
            gutter: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Columns {
    /// At least 1.
    pub count: u32,
    /// Between columns of equal width.
    pub space: Twips,
    /// For columns of unequal width: each one's width and the space after
    /// it. Empty for equal widths.
    pub widths: Vec<(Twips, Twips)>,
    /// A line between columns.
    pub separator: bool,
}

impl Default for Columns {
    fn default() -> Self {
        Self {
            count: 1,
            space: 720,
            widths: Vec::new(),
            separator: false,
        }
    }
}

/// Where a section starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SectionStart {
    #[default]
    NextPage,
    /// On the same page.
    Continuous,
    EvenPage,
    OddPage,
    NextColumn,
}

/// Which header or footer story the pages of a section take.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Marginals {
    pub default: Option<usize>,
    pub first: Option<usize>,
    pub even: Option<usize>,
}

/// Which of a section's headers (or footers) a page shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum MarginalSlot {
    /// Odd pages, and every page where the others are not asked for.
    #[default]
    Default,
    /// The first page of a section with a title page.
    First,
    /// Even pages of a document with different odd and even pages.
    Even,
}

/// Header or footer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MarginalKind {
    Header,
    Footer,
}

impl Marginals {
    pub fn get(&self, slot: MarginalSlot) -> Option<usize> {
        match slot {
            MarginalSlot::Default => self.default,
            MarginalSlot::First => self.first,
            MarginalSlot::Even => self.even,
        }
    }

    pub fn slot_mut(&mut self, slot: MarginalSlot) -> &mut Option<usize> {
        match slot {
            MarginalSlot::Default => &mut self.default,
            MarginalSlot::First => &mut self.first,
            MarginalSlot::Even => &mut self.even,
        }
    }
}

/// The grid East Asian documents set lines and characters on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DocGrid {
    pub kind: GridKind,
    /// The height of a line of the grid.
    pub line_pitch: Twips,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridKind {
    /// Lines only: each line of text takes a whole number of grid lines.
    Lines,
    /// Lines and characters.
    LinesAndChars,
    /// Characters snap, lines too.
    SnapToChars,
}

// ---------------------------------------------------------------------------
// Styles and lists
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Default)]
pub struct StyleSheet {
    /// In the file's order.
    pub styles: Vec<Style>,
    /// What a paragraph and its runs have with no style at all.
    pub default_para: ParaProps,
    pub default_run: RunLook,
    /// The id of the style paragraphs have when they name none (`Normal`).
    pub default_style: Option<Arc<str>>,
    /// What was changed or added since the file was read, for saving
    /// (`styles.xml` is rewritten only inside these styles). See
    /// [`edit::modify_style`].
    pub edits: Vec<StyleEdit>,
    /// Paragraph styles and the character styles they are linked to
    /// (`w:link`), as (paragraph style id, character style id). The two
    /// carry the same run properties: editing one edits the other.
    pub links: Vec<(Arc<str>, Arc<str>)>,
}

impl StyleSheet {
    pub fn get(&self, id: &str) -> Option<&Style> {
        self.styles.iter().find(|style| &*style.id == id)
    }

    /// The formatting a paragraph with style `id` has before its own: the
    /// style's, the default style's for `None` or an unknown id, or the
    /// document defaults.
    pub fn paragraph_look(&self, id: Option<&str>) -> (&ParaProps, &RunLook) {
        id.and_then(|id| self.get(id))
            .filter(|style| style.kind == StyleKind::Paragraph)
            .or_else(|| self.default_style.as_deref().and_then(|id| self.get(id)))
            .map_or((&self.default_para, &self.default_run), |style| {
                (&style.para, &style.run)
            })
    }

    /// The paragraph styles to offer in a style list: not hidden, best
    /// first.
    pub fn paragraph_styles(&self) -> Vec<&Style> {
        self.styles_of(StyleKind::Paragraph)
    }

    /// The table styles to offer: not hidden, best first.
    pub fn table_styles(&self) -> Vec<&Style> {
        self.styles_of(StyleKind::Table)
    }

    /// The character styles to offer: not hidden, best first.
    pub fn character_styles(&self) -> Vec<&Style> {
        self.styles_of(StyleKind::Character)
    }

    /// The style `id` is linked to (`w:link`), a paragraph style for a
    /// character style and the other way round.
    pub fn linked(&self, id: &str) -> Option<&Style> {
        self.links
            .iter()
            .find_map(|(p, c)| {
                if &**p == id {
                    Some(c)
                } else if &**c == id {
                    Some(p)
                } else {
                    None
                }
            })
            .and_then(|other| self.get(other))
    }

    fn styles_of(&self, kind: StyleKind) -> Vec<&Style> {
        let mut styles: Vec<&Style> = self
            .styles
            .iter()
            .filter(|style| style.kind == kind && !style.hidden)
            .collect();
        styles.sort_by_key(|style| (!style.quick, style.priority));
        styles
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    pub id: Arc<str>,
    /// The name shown to people (`heading 1`, `Normal`, `标题 1`).
    pub name: String,
    pub kind: StyleKind,
    pub based_on: Option<Arc<str>>,
    /// The style of the paragraph after one of this style.
    pub next: Option<Arc<str>>,
    /// Final, through the styles it is based on down to the document
    /// defaults. For a paragraph style: what a paragraph of that style has.
    pub para: ParaProps,
    /// For a paragraph style: its paragraphs' [`Paragraph::base`]. For a
    /// character style: the document defaults with what the style sets.
    pub run: RunLook,
    /// Not offered in style lists.
    pub hidden: bool,
    /// One of the styles a document puts forward (`qFormat`).
    pub quick: bool,
    /// Lower first in style lists.
    pub priority: u32,
    /// The paragraph fields the style itself sets (the others come from the
    /// style it is based on, or the document defaults).
    pub own_para: ParaFields,
    /// The same for the run fields.
    pub own_run: RunFields,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StyleKind {
    Paragraph,
    Character,
    Table,
    Numbering,
}

/// The lists of the document.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Numbering {
    pub lists: Vec<List>,
}

impl Numbering {
    pub fn get(&self, id: u32) -> Option<&List> {
        self.lists.iter().find(|list| list.id == id)
    }
}

/// A list: what paragraphs refer to (`numId`).
#[derive(Clone, Debug, PartialEq)]
pub struct List {
    pub id: u32,
    /// The definition it is an instance of (`abstractNumId`). Lists of the
    /// same definition count on from each other unless a level restarts.
    pub definition: u32,
    /// Level 0 first; up to nine.
    pub levels: Vec<ListLevel>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ListLevel {
    pub format: NumberFormat,
    /// `%1.`, `%1.%2`, `第%1章`, or the bullet character; `%n` is the
    /// number of level `n`.
    pub text: String,
    pub start: u32,
    /// This list starts the level again at this number, whatever its
    /// definition has counted (`startOverride`).
    pub restart: Option<u32>,
    pub suffix: Suffix,
    pub align: Align,
    /// What the level adds to the paragraph mark's look for the label.
    pub look: RunPatch,
    /// The indents the level gives its paragraphs. The reader has already
    /// put them into [`ParaProps`] where the paragraph sets none; they are
    /// here for paragraphs put on the level later.
    pub indent_left: Twips,
    pub first_line: Twips,
    /// Numbers in the label show as plain decimal whatever their own
    /// format (`isLgl`).
    pub legal: bool,
    /// When the level starts again (`w:lvlRestart`): `None` after any
    /// higher level is counted (the default); `Some(0)` never; `Some(n)`
    /// only after level `n` (1 for the top level) is counted.
    pub restart_after: Option<u8>,
    /// The paragraph style linked to the level (`w:pStyle`): the style's
    /// paragraphs are items at this level, which numbers headings.
    pub style: Option<Arc<str>>,
}

impl Default for ListLevel {
    fn default() -> Self {
        Self {
            format: NumberFormat::Decimal,
            text: "%1.".to_owned(),
            start: 1,
            restart: None,
            suffix: Suffix::Tab,
            align: Align::Left,
            look: RunPatch::default(),
            indent_left: 720,
            first_line: -360,
            legal: false,
            restart_after: None,
            style: None,
        }
    }
}

/// How numbers are written, for lists and page numbers.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum NumberFormat {
    #[default]
    Decimal,
    /// 01, 02.
    DecimalZero,
    LowerLetter,
    UpperLetter,
    LowerRoman,
    UpperRoman,
    /// The level's text is the bullet.
    Bullet,
    /// No number.
    None,
    /// ①②③.
    DecimalEnclosedCircle,
    /// １２３.
    DecimalFullWidth,
    /// 一、二、三 … 十、十一 (`chineseCounting`, `japaneseCounting`,
    /// `chineseCountingThousand`, `taiwaneseCounting`).
    ChineseCounting,
    /// 壹、贰、叁 (`chineseLegalSimplified`).
    ChineseLegal,
    /// 一〇、一一: digits one by one (`ideographDigital`,
    /// `japaneseDigitalTenThousand`).
    IdeographDigital,
    /// 甲乙丙丁 (`ideographTraditional`).
    IdeographTraditional,
    /// 子丑寅卯 (`ideographZodiac`).
    IdeographZodiac,
    /// アイウ (`aiueoFullWidth`, `aiueo`).
    Aiueo,
    /// イロハ (`irohaFullWidth`, `iroha`).
    Iroha,
    /// 1st, 2nd.
    Ordinal,
    /// Any other, as the file names it; written as decimal.
    Other(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> Block {
        Block::paragraph(Paragraph {
            runs: vec![Run::text(s, RunLook::default())],
            ..Paragraph::default()
        })
    }

    fn sample() -> Document {
        let cell = |s: &str| Cell {
            blocks: vec![text(s)],
            ..Cell::default()
        };
        let table = Table {
            columns: vec![2_000, 2_000],
            rows: vec![
                Row {
                    cells: vec![cell("a"), cell("b")],
                    ..Row::default()
                },
                Row {
                    cells: vec![cell("c"), cell("d")],
                    ..Row::default()
                },
            ],
            ..Table::default()
        };
        Document {
            body: Story {
                blocks: vec![text("one"), Block::table(table), text("two")],
                part: None,
            },
            ..Document::default()
        }
    }

    #[test]
    fn paragraphs_come_in_reading_order_with_their_paths() {
        let document = sample();
        let found: Vec<(Vec<u32>, String)> = document
            .paragraphs()
            .into_iter()
            .map(|(path, paragraph)| (path.steps, paragraph.text()))
            .collect();
        assert_eq!(
            found,
            vec![
                (vec![0], "one".to_owned()),
                (vec![1, 0, 0, 0], "a".to_owned()),
                (vec![1, 0, 1, 0], "b".to_owned()),
                (vec![1, 1, 0, 0], "c".to_owned()),
                (vec![1, 1, 1, 0], "d".to_owned()),
                (vec![2], "two".to_owned()),
            ]
        );
        assert_eq!(document.plain_text(), "one\na\nb\nc\nd\ntwo");
        let mut paths: Vec<Path> = document.paragraphs().into_iter().map(|(p, _)| p).collect();
        let sorted = paths.clone();
        paths.sort();
        assert_eq!(paths, sorted);
    }

    #[test]
    fn changing_a_paragraph_in_a_table_leaves_the_other_blocks_shared() {
        let before = sample();
        let mut after = before.clone();
        let path = Path::body(1).cell_block(1, 0, 0);
        after.paragraph_mut(&path).unwrap().runs[0].text = "changed".to_owned();
        assert_eq!(after.paragraph(&path).unwrap().text(), "changed");
        assert_eq!(before.paragraph(&path).unwrap().text(), "c");
        assert!(after.body.blocks[0].is(&before.body.blocks[0]));
        assert!(!after.body.blocks[1].is(&before.body.blocks[1]));
        assert!(after.body.blocks[2].is(&before.body.blocks[2]));
        // A path that leads nowhere changes nothing.
        let mut same = before.clone();
        assert!(same.paragraph_mut(&Path::from(vec![1, 9, 9, 9])).is_none());
        assert!(same.body.blocks[1].is(&before.body.blocks[1]));
    }

    #[test]
    fn siblings_are_the_body_or_the_cell() {
        let mut document = sample();
        assert_eq!(document.siblings(&Path::body(2)).unwrap().len(), 3);
        let inner = Path::body(1).cell_block(0, 1, 0);
        assert_eq!(document.siblings(&inner).unwrap().len(), 1);
        document.siblings_mut(&inner).unwrap().push(text("more"));
        assert_eq!(document.plain_text(), "one\na\nb\nmore\nc\nd\ntwo");
    }

    #[test]
    fn run_at_prefers_the_run_that_ends_at_a_boundary() {
        let look = RunLook::default();
        let paragraph = Paragraph {
            runs: vec![
                Run::text("ab", look.clone()),
                Run::object(Inline::Marker, look.clone()),
                Run::text("cd", look.clone()),
            ],
            ..Paragraph::default()
        };
        assert_eq!(paragraph.run_at(0), Some((0, 0)));
        assert_eq!(paragraph.run_at(1), Some((0, 1)));
        assert_eq!(paragraph.run_at(2), Some((0, 2)));
        assert_eq!(paragraph.run_at(3), Some((2, 1)));
        assert_eq!(paragraph.run_at(4), Some((2, 2)));
        assert_eq!(Paragraph::default().run_at(0), None);
    }

    #[test]
    fn a_paragraph_is_as_read_until_something_changes() {
        let look = RunLook::default();
        let run_source = Arc::new(RunSource {
            range: 10..40,
            parent: None,
            text: "hello".to_owned(),
            look: look.clone(),
            style: None,
            link: None,
            annotation: None,
            direct: RunFields::NONE,
        });
        let mut run = Run::text("hello", look.clone());
        run.source = Some(run_source.clone());
        let mut paragraph = Paragraph {
            runs: vec![run],
            ..Paragraph::default()
        };
        paragraph.source = Some(Arc::new(ParaSource {
            range: 0..50,
            runs: vec![run_source],
            props: paragraph.props.clone(),
            mark: paragraph.mark.clone(),
            section: None,
            changes: ParaChanges::default(),
            direct: ParaFields::NONE,
            mark_direct: RunFields::NONE,
            mark_style: None,
        }));
        assert!(paragraph.is_as_read());

        let mut typed = paragraph.clone();
        typed.runs[0].text.push('!');
        assert!(!typed.is_as_read());

        let mut bold = paragraph.clone();
        bold.runs[0].look.bold = true;
        assert!(!bold.is_as_read());

        let mut centred = paragraph.clone();
        centred.props.align = Align::Center;
        assert!(!centred.is_as_read());

        let mut added = paragraph.clone();
        added.runs.push(Run::text("more", look));
        assert!(!added.is_as_read());

        assert!(!paragraph.detached().is_as_read());
    }

    #[test]
    fn a_patch_sets_only_what_it_names() {
        let mut look = RunLook {
            italic: true,
            color: Some([1, 2, 3, 255]),
            ..RunLook::default()
        };
        RunPatch {
            bold: Some(true),
            color: Some(None),
            ..RunPatch::default()
        }
        .apply(&mut look);
        assert!(look.bold && look.italic);
        assert_eq!(look.color, None);
        assert!(RunPatch::default().is_empty());
    }

    #[test]
    fn sections_end_at_the_paragraphs_that_carry_them() {
        let mut document = sample();
        let landscape = Arc::new(Section {
            page: (16_838, 11_906),
            ..Section::default()
        });
        document.paragraph_mut(&Path::body(0)).unwrap().section = Some(landscape.clone());
        let sections = document.sections();
        assert_eq!(sections.len(), 2);
        assert_eq!(sections[0].0, 0);
        assert!(Arc::ptr_eq(sections[0].1, &landscape));
        assert_eq!(sections[1].0, 2);
    }
}
