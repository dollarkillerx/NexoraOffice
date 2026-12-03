//! Editing operations on a [`Document`]: typing, paragraphs, deleting,
//! formatting, lists, copying and undo.
//!
//! Everything here is a plain function on the model. There is no layout and
//! no toolkit: the view decides what a click, a key or a word is, and calls
//! these with positions.
//!
//! **Positions.** A [`Pos`] is a paragraph and a byte offset into its text.
//! Offsets are put on a `char` boundary; an offset inside a picture, a page
//! number or any other object is moved to the object's start (to its end
//! where a range's end is meant). A path that leads to no paragraph makes the
//! operation do nothing. No operation panics on a bad position.
//!
//! **What stays shared.** Only the paragraphs an operation changes are
//! copied; every other block stays the same [`Arc`], so layout caches and
//! saving see what has not changed. After an operation that adds, removes or
//! joins paragraphs or changes lists, [`Document::renumber`] has run.
//!
//! **Markers are never removed.** [`Inline::Marker`] runs (bookmarks, comment
//! ranges, field codes, tracked deletions) show nothing and take no room, so
//! a deletion cannot cover them. Where text around them goes, they stay at
//! the place the text was; where paragraphs are joined or removed, their
//! markers move into the paragraph that remains.
//!
//! **Tracked changes** are not recorded: typing and deleting are ordinary
//! edits. Text typed inside or at the end of an inserted range stays part of
//! the insertion; deleting text takes out inserted text like any other and
//! leaves the markers of deletions and comments. [`accept_all`],
//! [`reject_all`], [`accept_in`] and [`reject_in`] resolve them.
//!
//! **Where it works.** In any story: the body, headers and footers, footnotes
//! and endnotes, table cells in them included (a [`Pos`]'s path names its
//! story, see [`crate::StoryId`]). A range lives in one story: given two
//! places in different ones an operation does nothing. What makes no sense
//! outside the body is refused there: page and column breaks, and footnote
//! references (pasted ones are left out). A text box is a story of its own
//! (see [`crate::textbox`]) and is edited like one; text boxes are left out of
//! what is pasted into a text box. Footnotes, headers and footers are made by
//! [`insert_footnote`] and [`ensure_marginal`].

use std::sync::Arc;

use crate::{
    Align, Block, Break, Document, Inline, LineSpacing, List, ListLevel, ListRef, NumberFormat,
    Numbering, ParaProps, Paragraph, Path, Pos, Run, RunLook, RunPatch, StoryId, Suffix, Twips,
};

pub use bookmark::{Bookmark, BookmarkError, add_bookmark, remove_bookmark, remove_covered};
pub use clear::clear_formatting;
pub use comment::{
    add_comment, can_comment, can_edit_comment, can_reply_comment, delete_comment, reply_comment,
    set_comment_resolved, set_comment_text,
};
pub use foreign::{Foreign, for_other_document};
pub use link::{insert_link, link_range, set_link};
pub use marginal::{
    can_link, can_remove_marginal, can_unlink, different_odd_even, has_marginal, is_linked,
    link_to_previous, remove_marginal, set_different_odd_even, set_title_page, title_page, unlink,
};
pub use page::{
    ColumnSetup, MAX_COLUMNS, MAX_PAPER, MIN_COLUMN_WIDTH, MIN_PAPER, MIN_TEXT, MarginSide,
    Orientation, PageScope, PageSetup, PageSetupError, SectionBreak, has_section_break,
    insert_section_break, margin_limit, page_setup, remove_section_break, section_at,
    section_break_for, set_page_setup, validate as validate_page_setup,
};
pub use page_number::{
    MAX_PAGE_START, PAGE_NUMBER_FORMATS, PageNumbering, PageNumberingError, page_numbering,
    set_page_numbering,
};
pub use para::{
    MAX_INDENT, MAX_MULTIPLE, MAX_SPACING, MIN_EXACT_LINE, MIN_MULTIPLE, ParagraphField,
    ParagraphFormat, ParagraphFormatError, SpacingState, paragraph_format, set_page_break_before,
    set_paragraph_format, spacing_state, validate_format as validate_paragraph_format,
};
pub use para_border::{ParaBorderError, ParaBorderPatch, ParaBorderState};
pub use picture::{
    ImageFormat, MAX_CROP, PictureError, PictureLayout, drawing_at, drawing_editable, image_format,
    insert_picture, move_drawing, move_floating_drawing, picture_crop, picture_layout,
    resize_drawing, set_fitted_height, set_picture_crop, set_picture_layout, set_wrap_side,
    wrap_side,
};
pub use shapes::{
    FillState, GraphicKind, LineStyle, MAX_LINE, MIN_LINE, SHAPE_SIZE, ShapeKind, add_shape_text,
    can_add_shape_text, can_insert_shape, can_style, graphic_kind, insert_shape, set_shape_fill,
    set_shape_line, shape_fill, shape_line,
};
pub use story::{
    drop_notes_without_references, ensure_marginal, existing_marginal, insert_endnote,
    insert_footnote, insert_page_number,
};
pub use table::{
    BorderLook, BorderPreset, BorderScope, BorderState, CellLook, CellPos, CellRange, LookPatch,
    MAX_BORDER, MAX_ROW_HEIGHT, MAX_TABLE_WIDTH, MIN_BORDER, MIN_COLUMN, MIN_EXACT_ROW,
    TableStyleError, TableStyleState, available_width, block_rows, border_state, can_merge_cells,
    can_split_cell, can_unmerge_cell, cell_at, cell_look, cell_look_in, cell_range, check_table,
    column_widths, delete_columns, delete_rows, delete_table, distribute_columns, distribute_rows,
    fit_table, follow_table_styles, insert_columns, insert_rows, insert_table, merge_cells,
    move_column_border, row_heights, row_start, set_cell_align, set_cell_borders, set_cell_shading,
    set_column_width, set_columns_width, set_row_height, set_shading, set_table_align,
    set_table_look, set_table_style, space_for_block, split_cell, split_extent, table_align,
    table_style_of, table_styles, unmerge_cell,
};
pub use tabs::{
    MAX_TAB_POSITION, MAX_TAB_STOPS, MIN_TAB_GAP, TabError, default_tab, set_default_tab,
    set_tab_stops, tab_stops, validate_stops,
};
pub use text_box::{
    TEXT_BOX_SIZE, can_insert_text_box, can_select_text_box, insert_text_box, text_box_story_at,
};
pub use toc::{Toc, TocEntry, TocError, insert_toc, toc_entries, update_toc};
pub use track::{accept_all, accept_in, reject_all, reject_in};

/// How far one step of indenting moves a paragraph, in twips (half an inch).
pub const INDENT_STEP: Twips = 720;

// ---------------------------------------------------------------------------
// Selections
// ---------------------------------------------------------------------------

/// The text a user has selected: where it was started and where the caret is
/// now. The two are in either order.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Selection {
    pub anchor: Pos,
    pub focus: Pos,
}

impl Selection {
    pub fn new(anchor: Pos, focus: Pos) -> Self {
        Self { anchor, focus }
    }

    /// A caret: nothing selected.
    pub fn caret(pos: Pos) -> Self {
        Self {
            anchor: pos.clone(),
            focus: pos,
        }
    }

    /// The start and the end, in reading order.
    pub fn ordered(&self) -> (Pos, Pos) {
        if self.anchor <= self.focus {
            (self.anchor.clone(), self.focus.clone())
        } else {
            (self.focus.clone(), self.anchor.clone())
        }
    }

    pub fn is_caret(&self) -> bool {
        self.anchor == self.focus
    }
}

// ---------------------------------------------------------------------------
// Small helpers on paragraphs
// ---------------------------------------------------------------------------

/// `offset` on a boundary the text can be cut at: a `char` boundary, and not
/// inside an object (a picture, a page number, a ruby). Inside an object it
/// is the object's start, or, with `end_side`, its end.
fn snap(p: &Paragraph, offset: usize, end_side: bool) -> usize {
    let offset = offset.min(p.len());
    let mut start = 0;
    for run in &p.runs {
        let end = start + run.text.len();
        if offset <= start {
            break;
        }
        if offset < end {
            if run.is_text() {
                let mut at = offset - start;
                while !run.text.is_char_boundary(at) {
                    if end_side {
                        at += 1;
                    } else {
                        at -= 1;
                    }
                }
                return start + at;
            }
            return if end_side { end } else { start };
        }
        start = end;
    }
    offset
}

/// Where in `runs` a run that starts at `offset` goes, `offset` being on a
/// run boundary. At the end every marker is before it, at the start every
/// marker is after it; in between the markers that follow the text before
/// stay behind it only when they come before the next text.
fn cut_index(p: &Paragraph, offset: usize) -> usize {
    if offset == 0 {
        return 0;
    }
    if offset >= p.len() {
        return p.runs.len();
    }
    let mut start = 0;
    let mut index = 0;
    for (i, run) in p.runs.iter().enumerate() {
        let end = start + run.text.len();
        if !run.text.is_empty() {
            if end <= offset {
                index = i + 1;
            } else {
                break;
            }
        }
        start = end;
    }
    index
}

/// Make `offset` a boundary between runs, splitting a text run if it is
/// inside one; the index at which a run starting there goes.
fn split_run(p: &mut Paragraph, offset: usize) -> usize {
    let offset = snap(p, offset, false);
    let mut start = 0;
    for i in 0..p.runs.len() {
        let end = start + p.runs[i].text.len();
        if offset > start && offset < end {
            let tail = p.runs[i].text.split_off(offset - start);
            let mut right = p.runs[i].clone();
            right.text = tail;
            p.runs.insert(i + 1, right);
            return i + 1;
        }
        start = end;
    }
    cut_index(p, offset)
}

/// Where a new run typed at `offset` goes: at the cut. After a page number
/// (the result of a field) the field's end is zero-width and comes next;
/// the new run goes behind it, not into the result. At the end of the
/// paragraph the run still goes before tracked deletions that end it, as it
/// does anywhere else: after Backspace over the last word the text typed
/// next is before the struck word (as in Word), whatever its look; text of
/// the look of the run before joins that run and so lands there too.
fn insert_index(p: &mut Paragraph, offset: usize) -> usize {
    let mut index = split_run(p, offset);
    if offset >= p.len() {
        let is_deletion = |run: &Run| {
            run.text.is_empty() && matches!(run.annotation, Some(crate::Annotation::Deleted(_)))
        };
        while index > 0 && is_deletion(&p.runs[index - 1]) {
            index -= 1;
        }
    }
    if index > 0 && matches!(p.runs[index - 1].kind, Inline::PageNumber(_)) {
        while index < p.runs.len() && p.runs[index].text.is_empty() {
            index += 1;
        }
    }
    index
}

/// Neighbouring text runs that have the same look and are one run's pieces
/// (or were both made here) become one again.
fn merge_runs(p: &mut Paragraph) {
    let mut i = 0;
    while i + 1 < p.runs.len() {
        let (a, b) = (&p.runs[i], &p.runs[i + 1]);
        let joinable = a.is_text()
            && b.is_text()
            && a.same_look(b)
            && match (&a.source, &b.source) {
                (None, None) => true,
                (Some(x), Some(y)) => Arc::ptr_eq(x, y),
                _ => false,
            };
        if joinable {
            let next = p.runs.remove(i + 1);
            p.runs[i].text.push_str(&next.text);
        } else {
            i += 1;
        }
    }
}

/// Take text `a..b` out of a paragraph. Objects the range touches go whole;
/// markers stay. The offset the text now starts at.
fn remove_range(p: &mut Paragraph, a: usize, b: usize) -> usize {
    let a = snap(p, a, false);
    let b = snap(p, b, true).max(a);
    if a == b {
        return a;
    }
    let mut start = 0;
    let mut out: Vec<Run> = Vec::with_capacity(p.runs.len());
    for mut run in std::mem::take(&mut p.runs) {
        let end = start + run.text.len();
        if run.text.is_empty() || end <= a || start >= b {
            out.push(run);
        } else if a <= start && end <= b {
            // Covered whole: dropped.
        } else if run.is_text() {
            let from = a.saturating_sub(start);
            let to = (b - start).min(run.text.len());
            run.text.replace_range(from..to, "");
            out.push(run);
        } else {
            // An object the range only touches goes whole, but snapping has
            // made that impossible: keep it.
            out.push(run);
        }
        start = end;
    }
    p.runs = out;
    merge_runs(p);
    a
}

fn markers_of(p: &Paragraph) -> impl Iterator<Item = &Run> {
    p.runs
        .iter()
        .filter(|run| matches!(run.kind, Inline::Marker))
        // A tracked insertion or deletion goes with the content it is in.
        .filter(|run| {
            !matches!(
                run.annotation,
                Some(crate::Annotation::Inserted(_) | crate::Annotation::Deleted(_))
            )
        })
}

/// Every marker under `block`, in reading order.
fn collect_markers(block: &Block, out: &mut Vec<Run>) {
    match block {
        Block::Paragraph(p) => out.extend(markers_of(p).cloned()),
        Block::Table(t) => {
            for row in &t.rows {
                for cell in &row.cells {
                    for block in &cell.blocks {
                        collect_markers(block, out);
                    }
                }
            }
        }
    }
}

macro_rules! rebase_fields {
    ($look:ident, $old:ident, $new:ident: $($field:ident),+) => {
        $( if $look.$field == $old.$field { $look.$field = $new.$field.clone(); } )+
    };
}

/// Where a look had what its paragraph's `old` base gave it, it now has what
/// `new` gives: it was inherited, so it follows. What the run set itself
/// stays.
pub fn rebase_look(look: &mut RunLook, old: &RunLook, new: &RunLook) {
    rebase_fields!(
        look, old, new: font, east_asian_font, size, bold, italic, underline, strike,
        double_strike, color, highlight, shading, position, caps, small_caps, hidden, spacing,
        scale, raise
    );
}

fn take_paragraph(arc: Arc<Paragraph>) -> Paragraph {
    Arc::try_unwrap(arc).unwrap_or_else(|shared| (*shared).clone())
}

/// `pos` with a valid path and an offset on a boundary, or `None`.
fn locate(doc: &Document, pos: &Pos) -> Option<Pos> {
    let p = doc.paragraph(&pos.path)?;
    Some(Pos::new(pos.path.clone(), snap(p, pos.offset, false)))
}

/// The paragraphs from `from` to `to` (both inclusive), by path.
fn paths_between(doc: &Document, from: &Path, to: &Path) -> Vec<Path> {
    doc.paragraphs_in(from.story)
        .into_iter()
        .map(|(path, _)| path)
        .filter(|path| path >= from && path <= to)
        .collect()
}

/// The two ends of a range in order, each on a boundary: the start is moved
/// back out of a char or an object, the end forward; `None` if either path
/// is bad.
fn ends(doc: &Document, from: &Pos, to: &Pos) -> Option<(Pos, Pos)> {
    // A range lives in one story.
    if from.path.story != to.path.story {
        return None;
    }
    let (a, b) = if from <= to { (from, to) } else { (to, from) };
    let start = Pos::new(
        a.path.clone(),
        snap(doc.paragraph(&a.path)?, a.offset, false),
    );
    let end = Pos::new(
        b.path.clone(),
        snap(doc.paragraph(&b.path)?, b.offset, true),
    );
    Some((start, end))
}

// ---------------------------------------------------------------------------
// Typing
// ---------------------------------------------------------------------------

/// Put `text` at `at` and return where the caret goes.
///
/// `\n` starts a new paragraph as [`split_paragraph`] does, `\t` is a tab,
/// other control characters (and U+FFFC) are dropped. The text takes `look`,
/// or with `None` the look text typed there has ([`Paragraph::look_at`]). It
/// extends the text run it is typed into or at the end of when that has the
/// same look (so a run that was read keeps its source and merely has other
/// text); otherwise it becomes a run of its own, which does not take a
/// hyperlink the look was given explicitly against.
pub fn insert_text(doc: &mut Document, at: &Pos, text: &str, look: Option<&RunLook>) -> Pos {
    let Some(mut pos) = locate(doc, at) else {
        return at.clone();
    };
    let mut chunk = String::new();
    for c in text.chars() {
        match c {
            '\n' => {
                pos = flush(doc, pos, &mut chunk, look);
                pos = split_paragraph(doc, &pos);
            }
            '\t' => {
                pos = flush(doc, pos, &mut chunk, look);
                pos = insert_object(doc, &pos, Inline::Tab, look);
            }
            '\u{FFFC}' | '\u{FFFE}' | '\u{FFFF}' => {}
            c if c.is_control() => {}
            c => chunk.push(c),
        }
    }
    flush(doc, pos, &mut chunk, look)
}

fn flush(doc: &mut Document, pos: Pos, chunk: &mut String, look: Option<&RunLook>) -> Pos {
    if chunk.is_empty() {
        return pos;
    }
    let text = std::mem::take(chunk);
    insert_plain(doc, &pos, &text, look)
}

/// Text with no control characters, into one paragraph.
fn insert_plain(doc: &mut Document, at: &Pos, text: &str, look: Option<&RunLook>) -> Pos {
    let Some(p) = doc.paragraph_mut(&at.path) else {
        return at.clone();
    };
    let offset = snap(p, at.offset, false);
    let want = look.cloned().unwrap_or_else(|| p.look_at(offset).clone());

    // The run that has the place at its end or inside, and the one that
    // starts there.
    let (mut before, mut after) = (None, None);
    let mut start = 0;
    for (i, run) in p.runs.iter().enumerate() {
        let end = start + run.text.len();
        if !run.text.is_empty() {
            if offset > start && offset <= end {
                before = Some((i, start));
            }
            if offset == start && after.is_none() {
                after = Some((i, start));
            }
        }
        start = end;
    }
    let result = Pos::new(at.path.clone(), offset + text.len());
    // Text typed before a tracked deletion stays before it: it does not join
    // the run that starts behind the deletion.
    if let Some((i, _)) = after {
        let cut = cut_index(p, offset);
        if p.runs[cut.min(i)..i]
            .iter()
            .any(|run| matches!(run.annotation, Some(crate::Annotation::Deleted(_))))
        {
            after = None;
        }
    }
    if let Some((i, run_start)) = before
        && p.runs[i].is_text()
        && p.runs[i].look == want
    {
        p.runs[i].text.insert_str(offset - run_start, text);
        return result;
    }
    if let Some((i, _)) = after
        && p.runs[i].is_text()
        && p.runs[i].look == want
    {
        p.runs[i].text.insert_str(0, text);
        return result;
    }
    let mut run = Run::text(text, want);
    if look.is_none()
        && let Some((i, _)) = before
    {
        run.style = p.runs[i].style.clone();
        run.link = p.runs[i].link.clone();
    }
    // Typed into or at the end of an inserted range, it is part of it.
    if let Some((i, _)) = before {
        run.annotation = inserted(&p.runs[i]);
    }
    let index = insert_index(p, offset);
    p.runs.insert(index, run);
    result
}

/// The annotation of a run that is inside a tracked insertion, for text typed
/// next to it.
fn inserted(run: &Run) -> Option<crate::Annotation> {
    matches!(run.annotation, Some(crate::Annotation::Inserted(_)))
        .then(|| run.annotation.clone())
        .flatten()
}

/// A tab, line break or other single thing at `at`.
fn insert_object(doc: &mut Document, at: &Pos, kind: Inline, look: Option<&RunLook>) -> Pos {
    let Some(p) = doc.paragraph_mut(&at.path) else {
        return at.clone();
    };
    let offset = snap(p, at.offset, false);
    let want = look.cloned().unwrap_or_else(|| p.look_at(offset).clone());
    let neighbour = p.run_at(offset).map(|(i, _)| i);
    let mut run = Run::object(kind, want);
    if look.is_none()
        && let Some(i) = neighbour
    {
        run.style = p.runs[i].style.clone();
        run.link = p.runs[i].link.clone();
    }
    if let Some(i) = neighbour
        && offset > 0
    {
        run.annotation = inserted(&p.runs[i]);
    }
    let size = run.text.len();
    let index = insert_index(p, offset);
    p.runs.insert(index, run);
    Pos::new(at.path.clone(), offset + size)
}

/// A line, page or column break at `at`; where the caret goes.
pub fn insert_break(doc: &mut Document, at: &Pos, kind: Break) -> Pos {
    // A page or column break has no meaning in a header, a footer or a note.
    if kind != Break::Line && !at.path.story.is_body() {
        return at.clone();
    }
    insert_object(doc, at, Inline::Break(kind), None)
}

// ---------------------------------------------------------------------------
// Paragraphs
// ---------------------------------------------------------------------------

/// Enter: cut the paragraph at `at`. The second half is a new paragraph with
/// the same properties; its runs keep their sources. The paragraph mark that
/// carried a section stays at the end, so the second half carries it. At the
/// end of a paragraph whose style names a next style (a heading) the new
/// paragraph is of that style. Enter in an empty list item takes it out of
/// the list instead. Where the caret goes: the start of the second half.
pub fn split_paragraph(doc: &mut Document, at: &Pos) -> Pos {
    let Some(at) = locate(doc, at) else {
        return at.clone();
    };
    if let Some(p) = doc.paragraph(&at.path)
        && p.props.list.is_some()
        && p.is_empty()
    {
        remove_from_list(doc, &at.path);
        doc.renumber();
        return at;
    }
    split_raw(doc, &at, true)
}

/// The cut itself, without the rules for list items.
fn split_raw(doc: &mut Document, at: &Pos, next_style: bool) -> Pos {
    let styles = doc.styles.clone();
    let Some(p) = doc.paragraph_mut(&at.path) else {
        return at.clone();
    };
    let offset = snap(p, at.offset, false);
    let at_end = offset >= p.len();
    let cut = if at_end {
        p.runs.len()
    } else {
        split_run(p, offset)
    };
    let tail: Vec<Run> = p.runs.split_off(cut);
    let mut second = Paragraph {
        runs: tail,
        props: p.props.clone(),
        base: p.base.clone(),
        mark: p.mark.clone(),
        label: None,
        section: p.section.take(),
        source: p.source.clone(),
        // The mark at the end of the text is the second half's; a change of
        // formatting stays with the first half, which keeps the element it
        // was recorded in.
        changes: {
            let mut marks = std::mem::take(&mut p.changes);
            p.changes.formatting = std::mem::take(&mut marks.formatting);
            p.changes.was = marks.was.take();
            marks
        },
        // The markers between blocks stay before the first half.
        lead: Vec::new(),
    };
    if at_end
        && next_style
        && let Some(next) = p
            .props
            .style
            .as_deref()
            .and_then(|id| styles.get(id))
            .and_then(|style| style.next.as_deref())
            .filter(|id| Some(*id) != p.props.style.as_deref())
            .and_then(|id| styles.get(id))
            .filter(|style| style.kind == crate::StyleKind::Paragraph)
    {
        let old = styles.paragraph_look(p.props.style.as_deref()).1;
        second.props = next.para.clone();
        second.base = rebased(&p.base, old, &next.run, &styles.default_run);
        second.mark = second.base.clone();
        second.source = None;
    }
    let index = at.path.steps.last().copied().unwrap_or(0) as usize;
    let mut path = at.path.steps.clone();
    if let Some(siblings) = doc.siblings_mut(&at.path)
        && index < siblings.len()
    {
        siblings.insert(index + 1, Block::paragraph(second));
        *path.last_mut().expect("a path has steps") += 1;
    }
    doc.renumber();
    Pos::new(at.path.with_steps(path), 0)
}

// ---------------------------------------------------------------------------
// Deleting
// ---------------------------------------------------------------------------

/// Take out the text between `from` and `to` (in either order) and return
/// the caret's place: the start of the range.
///
/// Objects the range covers or touches go whole. Markers stay. Within one
/// paragraph the text goes; across paragraphs of the same container (the body
/// or one cell) the paragraphs in between go and the two ends are joined,
/// keeping the first one's properties and the second one's section. A range
/// that covers several cells, or starts or ends outside the table it touches,
/// only empties the text it covers: no paragraphs are joined across a cell or
/// table boundary and no row is removed. A table that lies entirely inside
/// the range is removed.
pub fn delete(doc: &mut Document, from: &Pos, to: &Pos) -> Pos {
    let Some((f, t)) = ends(doc, from, to) else {
        return from.clone();
    };
    if f == t {
        return f;
    }
    // A note goes with the last reference to it.
    let refs = story::refs_between(doc, &f.path, &t.path);
    let caret = delete_range(doc, &f, &t);
    story::drop_lost_notes(doc, &refs);
    caret
}

fn delete_range(doc: &mut Document, f: &Pos, t: &Pos) -> Pos {
    let (f, t) = (f.clone(), t.clone());
    if f.path == t.path {
        let Some(p) = doc.paragraph_mut(&f.path) else {
            return f;
        };
        let at = remove_range(p, f.offset, t.offset);
        return Pos::new(f.path, at);
    }
    let n = f.path.steps.len();
    let same_container = n == t.path.steps.len() && f.path.steps[..n - 1] == t.path.steps[..n - 1];
    let caret = if same_container {
        delete_joining(doc, &f, &t)
    } else {
        delete_across(doc, &f, &t)
    };
    doc.renumber();
    caret
}

/// Both ends are paragraphs of the same container: what is between them
/// goes, and they become one.
fn delete_joining(doc: &mut Document, f: &Pos, t: &Pos) -> Pos {
    let fi = f.path.steps[f.path.steps.len() - 1] as usize;
    let ti = t.path.steps[t.path.steps.len() - 1] as usize;
    let mut moved: Vec<Run> = Vec::new();
    let Some(siblings) = doc.siblings_mut(&f.path) else {
        return f.clone();
    };
    if ti >= siblings.len() || fi >= ti {
        return f.clone();
    }
    for block in &siblings[fi + 1..ti] {
        collect_markers(block, &mut moved);
    }
    siblings.drain(fi + 1..ti);
    let Block::Paragraph(last) = siblings.remove(fi + 1) else {
        return f.clone();
    };
    let mut last = take_paragraph(last);
    remove_range(&mut last, 0, t.offset);
    let Some(first) = doc.paragraph_mut(&f.path) else {
        return f.clone();
    };
    let at = remove_range(first, f.offset, usize::MAX);
    first.runs.extend(moved);
    for mut run in last.runs {
        rebase_look(&mut run.look, &last.base, &first.base);
        first.runs.push(run);
    }
    first.section = last.section;
    // The mark that ends the joined paragraph is the second one's.
    first.changes = last.changes;
    merge_runs(first);
    Pos::new(f.path.clone(), at)
}

/// The ends are in different containers: empty what is covered, remove what
/// is covered whole, join nothing.
fn delete_across(doc: &mut Document, f: &Pos, t: &Pos) -> Pos {
    let (bi, bj) = (f.path.top(), t.path.top());
    // The two ends' own text.
    let mut at = f.offset;
    if let Some(p) = doc.paragraph_mut(&f.path) {
        at = remove_range(p, f.offset, usize::MAX);
    }
    if let Some(p) = doc.paragraph_mut(&t.path) {
        remove_range(p, 0, t.offset);
    }
    // Whole blocks of the body between the two ends.
    let mut moved: Vec<Run> = Vec::new();
    let mut t = t.clone();
    let story = f.path.story;
    let blocks = doc.story_blocks(story).map_or(0, |b| b.len());
    if bj > bi + 1 && bj <= blocks {
        let Some(all) = doc.story_blocks_mut(story) else {
            return f.clone();
        };
        for block in &all[bi + 1..bj] {
            collect_markers(block, &mut moved);
        }
        all.drain(bi + 1..bj);
        t.path.steps[0] = (bi + 1) as u32;
    }
    // Tables that are cut through: empty the paragraphs between, remove the
    // tables that are inside.
    let bj = t.path.top();
    if let Some(all) = doc.story_blocks_mut(story) {
        clear_between(all, bi, &[], f, &t, &mut moved);
        if bj != bi {
            clear_between(all, bj, &[], f, &t, &mut moved);
        }
    }
    if !moved.is_empty()
        && let Some(p) = doc.paragraph_mut(&f.path)
    {
        p.runs.extend(moved);
    }
    Pos::new(f.path.clone(), at)
}

/// In `blocks[index]`, if it is a table the range cuts through: empty the
/// paragraphs strictly between `f` and `t`, and take out the nested tables
/// that lie wholly between them.
fn clear_between(
    blocks: &mut [Block],
    index: usize,
    prefix: &[u32],
    f: &Pos,
    t: &Pos,
    moved: &mut Vec<Run>,
) {
    let mut here = prefix.to_vec();
    here.push(index as u32);
    // Look before copying: a table the range does not touch stays shared.
    let Some(block @ Block::Table(_)) = blocks.get(index) else {
        return;
    };
    let (first, last) = table_span(f.path.story, block, &here);
    if last < f.path || first > t.path {
        return;
    }
    let Some(Block::Table(table)) = blocks.get_mut(index) else {
        return;
    };
    let table = Arc::make_mut(table);
    for (r, row) in table.rows.iter_mut().enumerate() {
        for (c, cell) in row.cells.iter_mut().enumerate() {
            let mut inner = here.clone();
            inner.extend([r as u32, c as u32]);
            clear_cell(&mut cell.blocks, &inner, f, t, moved);
        }
    }
}

fn clear_cell(blocks: &mut Vec<Block>, prefix: &[u32], f: &Pos, t: &Pos, moved: &mut Vec<Run>) {
    let mut k = 0;
    while k < blocks.len() {
        let mut here = prefix.to_vec();
        here.push(k as u32);
        if blocks[k].as_table().is_some() {
            let (first, last) = table_span(f.path.story, &blocks[k], &here);
            if first > f.path && last < t.path {
                collect_markers(&blocks[k], moved);
                blocks.remove(k);
                continue;
            }
            clear_between(blocks, k, prefix, f, t, moved);
        } else if f.path.with_steps(here.clone()) > f.path
            && f.path.with_steps(here) < t.path
            && let Block::Paragraph(p) = &mut blocks[k]
            && !p.is_empty()
        {
            let p = Arc::make_mut(p);
            let len = p.len();
            remove_range(p, 0, len);
        }
        k += 1;
    }
    // A cell ends with a paragraph and has at least one.
    if blocks.last().is_none_or(|b| b.as_table().is_some()) {
        blocks.push(Block::paragraph(Paragraph::default()));
    }
}

/// The paths of the first and last paragraph of the table `block` that is
/// at `path`.
fn table_span(story: StoryId, block: &Block, path: &[u32]) -> (Path, Path) {
    let inner = crate::paragraphs_of(std::slice::from_ref(block));
    let make = |steps: Vec<u32>| Path { story, steps };
    let full = |p: &Path| {
        let mut steps = path.to_vec();
        steps.extend_from_slice(&p.steps[1..]);
        make(steps)
    };
    match (inner.first(), inner.last()) {
        (Some((a, _)), Some((b, _))) => (full(a), full(b)),
        _ => (make(path.to_vec()), make(path.to_vec())),
    }
}

/// Backspace: take out the char before the caret. At the start of a list item
/// the item first leaves the list; at the start of a paragraph the paragraph
/// is joined to the one before it, unless that is a table or there is none
/// in this body or cell, when nothing happens.
pub fn delete_backward(doc: &mut Document, at: &Pos) -> Pos {
    let Some(at) = locate(doc, at) else {
        return at.clone();
    };
    let Some(p) = doc.paragraph(&at.path) else {
        return at;
    };
    if at.offset > 0 {
        let text = p.text();
        let before = text[..at.offset]
            .char_indices()
            .next_back()
            .map_or(0, |(i, _)| i);
        return delete(doc, &Pos::new(at.path.clone(), before), &at);
    }
    if p.props.list.is_some() {
        remove_from_list(doc, &at.path);
        doc.renumber();
        return at;
    }
    let index = at.path.steps.last().copied().unwrap_or(0) as usize;
    if index == 0 {
        return at;
    }
    let mut previous = at.path.clone();
    *previous.steps.last_mut().expect("a path has steps") -= 1;
    match doc.paragraph(&previous) {
        Some(prev) => {
            let end = Pos::new(previous, prev.len());
            delete(doc, &end, &at)
        }
        None => at,
    }
}

/// Delete: take out the char after the caret; at the end of a paragraph join
/// the next one, unless that is a table or there is none in this body or
/// cell, when nothing happens.
pub fn delete_forward(doc: &mut Document, at: &Pos) -> Pos {
    let Some(at) = locate(doc, at) else {
        return at.clone();
    };
    let Some(p) = doc.paragraph(&at.path) else {
        return at;
    };
    if at.offset < p.len() {
        let text = p.text();
        let after = text[at.offset..]
            .chars()
            .next()
            .map_or(at.offset, |c| at.offset + c.len_utf8());
        delete(doc, &at, &Pos::new(at.path.clone(), after));
        return at;
    }
    let mut next = at.path.clone();
    *next.steps.last_mut().expect("a path has steps") += 1;
    if doc.paragraph(&next).is_some() {
        delete(doc, &at, &Pos::new(next, 0));
    }
    at
}

// ---------------------------------------------------------------------------
// Character formatting
// ---------------------------------------------------------------------------

/// Apply `patch` to the text from `from` to `to`: runs are split at the
/// ends, the patch goes on the text and object runs inside, and neighbouring
/// runs that end up the same become one where that loses nothing. A paragraph
/// wholly inside the range gets the patch on its mark too, and so does an
/// empty paragraph the caret is in.
pub fn apply_run_patch(doc: &mut Document, from: &Pos, to: &Pos, patch: &RunPatch) {
    if patch.is_empty() {
        return;
    }
    let Some((f, t)) = ends(doc, from, to) else {
        return;
    };
    let mut marks = false;
    for path in paths_between(doc, &f.path, &t.path) {
        let Some(p) = doc.paragraph(&path) else {
            continue;
        };
        let len = p.len();
        let a = if path == f.path { f.offset } else { 0 };
        let b = if path == t.path { t.offset } else { len };
        let whole = (path > f.path || (path == f.path && f.offset == 0)) && path < t.path;
        let empty_caret = f == t && p.is_empty();
        let mark_changes = (whole || empty_caret) && changed_by(patch, &p.mark);
        let run_changes = a < b && range_changes(p, a, b, patch);
        if !mark_changes && !run_changes {
            continue;
        }
        let Some(p) = doc.paragraph_mut(&path) else {
            continue;
        };
        if mark_changes {
            patch.apply(&mut p.mark);
            marks = true;
        }
        if run_changes {
            split_run(p, b);
            split_run(p, a);
            let mut start = 0;
            for run in &mut p.runs {
                let end = start + run.text.len();
                if !run.text.is_empty() && start >= a && end <= b {
                    patch.apply(&mut run.look);
                }
                start = end;
            }
            merge_runs(p);
        }
    }
    // A list label is made from the mark.
    if marks {
        doc.renumber();
    }
}

fn changed_by(patch: &RunPatch, look: &RunLook) -> bool {
    let mut after = look.clone();
    patch.apply(&mut after);
    after != *look
}

/// Whether the patch changes the look of any run in `a..b`.
fn range_changes(p: &Paragraph, a: usize, b: usize, patch: &RunPatch) -> bool {
    let mut start = 0;
    for run in &p.runs {
        let end = start + run.text.len();
        if !run.text.is_empty() && start < b && end > a && changed_by(patch, &run.look) {
            return true;
        }
        start = end;
    }
    false
}

// ---------------------------------------------------------------------------
// Paragraph formatting
// ---------------------------------------------------------------------------

/// Change the paragraphs the range touches; `change` says whether it did
/// anything, and a paragraph it did nothing to stays shared.
fn for_paragraphs(
    doc: &mut Document,
    from: &Pos,
    to: &Pos,
    mut change: impl FnMut(&mut Paragraph),
    probe: impl Fn(&Paragraph) -> bool,
) {
    let Some((f, t)) = ends(doc, from, to) else {
        return;
    };
    for path in paths_between(doc, &f.path, &t.path) {
        let wanted = doc.paragraph(&path).is_some_and(&probe);
        if wanted && let Some(p) = doc.paragraph_mut(&path) {
            change(p);
        }
    }
}

pub fn set_align(doc: &mut Document, from: &Pos, to: &Pos, align: Align) {
    for_paragraphs(
        doc,
        from,
        to,
        |p| {
            p.props.align = align;
        },
        |p| p.props.align != align,
    );
}

/// Move the left indent by `steps` times [`INDENT_STEP`] (negative to take
/// out); never below zero.
pub fn change_indent(doc: &mut Document, from: &Pos, to: &Pos, steps: i32) {
    let target =
        |p: &Paragraph| (p.props.indent_left + steps.saturating_mul(INDENT_STEP)).clamp(0, 31_680);
    for_paragraphs(
        doc,
        from,
        to,
        |p| {
            p.props.indent_left = target(p);
        },
        |p| p.props.indent_left != target(p),
    );
}

pub fn set_line_spacing(doc: &mut Document, from: &Pos, to: &Pos, line: LineSpacing) {
    for_paragraphs(
        doc,
        from,
        to,
        |p| {
            p.props.line = line;
        },
        |p| p.props.line != line,
    );
}

pub fn set_space_before(doc: &mut Document, from: &Pos, to: &Pos, space: Twips) {
    let space = space.clamp(0, para::MAX_SPACING);
    for_paragraphs(
        doc,
        from,
        to,
        |p| {
            // A space set by hand replaces an automatic one.
            p.props.space_before = space;
            p.props.space_before_auto = false;
        },
        |p| p.props.space_before != space || p.props.space_before_auto,
    );
}

pub fn set_space_after(doc: &mut Document, from: &Pos, to: &Pos, space: Twips) {
    let space = space.clamp(0, para::MAX_SPACING);
    for_paragraphs(
        doc,
        from,
        to,
        |p| {
            p.props.space_after = space;
            p.props.space_after_auto = false;
        },
        |p| p.props.space_after != space || p.props.space_after_auto,
    );
}

/// Give the paragraphs the range touches the paragraph style `style_id`: its
/// properties and base look, with what the table style of the cell a
/// paragraph is in gives it where the style sets nothing ([`style_base`]).
/// Where a run's look had what the old base gave it (it was inherited) it
/// takes the new base's; what the run set stays. A name that is no paragraph
/// style does nothing.
pub fn set_style(doc: &mut Document, from: &Pos, to: &Pos, style_id: &str) {
    let styles = doc.styles.clone();
    if !styles
        .get(style_id)
        .is_some_and(|s| s.kind == crate::StyleKind::Paragraph)
    {
        return;
    }
    let Some((f, t)) = ends(doc, from, to) else {
        return;
    };
    for path in paths_between(doc, &f.path, &t.path) {
        let layer = cell_layer_of(doc, &path);
        let (props, base) = style_base(&styles, layer.as_deref(), Some(style_id));
        let wanted = doc
            .paragraph(&path)
            .is_some_and(|p| p.props != props || p.base != base);
        if !wanted {
            continue;
        }
        if let Some(p) = doc.paragraph_mut(&path) {
            for run in &mut p.runs {
                rebase_look(&mut run.look, &p.base, &base);
            }
            rebase_look(&mut p.mark, &p.base, &base);
            p.base = base;
            p.props = props;
        }
    }
    doc.renumber();
}

/// What the table style of the cell `path` is in gives its paragraphs.
fn cell_layer_of(doc: &Document, path: &Path) -> Option<Arc<crate::CellLayer>> {
    let (table, row, cell, _) = path.in_cell()?;
    doc.block(&table)?
        .as_table()?
        .rows
        .get(row)?
        .cells
        .get(cell)?
        .layer
        .clone()
}

/// The fields that the style `style` (the default one for `None`) or a style
/// it is based on sets itself.
fn chain_own(
    styles: &crate::StyleSheet,
    style: Option<&str>,
) -> (crate::ParaFields, crate::RunFields) {
    let (mut para, mut run) = (crate::ParaFields::NONE, crate::RunFields::NONE);
    let mut at = style.or(styles.default_style.as_deref()).map(str::to_owned);
    for _ in 0..64 {
        let Some(s) = at.as_deref().and_then(|id| styles.get(id)) else {
            break;
        };
        para.insert(s.own_para);
        run.insert(s.own_run);
        at = s.based_on.as_deref().map(str::to_owned);
    }
    (para, run)
}

/// The properties and the base look a paragraph of style `style` (`None`
/// for the document's default style) has in a cell whose table style gives
/// `layer`, built the way the reader builds them: the document defaults,
/// then the table style, then the paragraph style. What the paragraph style
/// sets is what differs from the document defaults (the style sheet is
/// final and does not say which values were written in the style); where it
/// sets nothing, the table style's value shows through. The fields a style
/// is known to set itself ([`crate::Style::own_run`]) are its own even where
/// they equal the document default.
pub fn style_base(
    styles: &crate::StyleSheet,
    layer: Option<&crate::CellLayer>,
    style: Option<&str>,
) -> (ParaProps, RunLook) {
    let (para, run) = styles.paragraph_look(style);
    let (mut para, mut run) = (para.clone(), run.clone());
    let Some(layer) = layer else {
        return (para, run);
    };
    // What the style, or a style it is based on, writes out itself is the
    // style's, even where it equals the document default.
    let (own_para, own_run) = chain_own(styles, style);
    macro_rules! layered {
        ($out:ident, $layer:expr, $defaults:expr, $own:expr, $ty:ident; $($f:ident = $flag:ident),+) => {
            $( if $out.$f == $defaults.$f && $layer.$f != $defaults.$f
                && !$own.contains(crate::$ty::$flag)
            {
                $out.$f = $layer.$f.clone();
            } )+
        };
    }
    layered!(
        run, layer.run, styles.default_run, own_run, RunFields;
        font = FONT, east_asian_font = EAST_ASIAN_FONT, size = SIZE, bold = BOLD,
        italic = ITALIC, underline = UNDERLINE, strike = STRIKE,
        double_strike = DOUBLE_STRIKE, color = COLOR, highlight = HIGHLIGHT,
        shading = SHADING, position = POSITION, caps = CAPS, small_caps = SMALL_CAPS,
        hidden = HIDDEN, spacing = SPACING, scale = SCALE, raise = RAISE
    );
    layered!(
        para, layer.para, styles.default_para, own_para, ParaFields;
        align = ALIGN, indent_left = LEFT, indent_right = RIGHT, first_line = FIRST,
        space_before = BEFORE, space_after = AFTER, line = LINE,
        contextual_spacing = CONTEXTUAL, keep_next = KEEP_NEXT, keep_lines = KEEP_LINES,
        page_break_before = PAGE_BREAK, widow_control = WIDOW, outline_level = OUTLINE,
        tabs = TABS, borders = BORDERS, border_between = BORDERS, shading = SHADING,
        snap_to_grid = SNAP
    );
    (para, run)
}

/// The base look of a paragraph that moves from the style whose look is
/// `old` to the one whose look is `new`: what it had from the old style
/// follows; what a table style gave it stays unless the new style sets it
/// (differs from the document defaults `defaults`).
fn rebased(base: &RunLook, old: &RunLook, new: &RunLook, defaults: &RunLook) -> RunLook {
    let mut out = base.clone();
    macro_rules! field {
        ($($f:ident),+) => {
            $( if out.$f == old.$f || new.$f != defaults.$f { out.$f = new.$f.clone(); } )+
        };
    }
    field!(
        font,
        east_asian_font,
        size,
        bold,
        italic,
        underline,
        strike,
        double_strike,
        color,
        highlight,
        shading,
        position,
        caps,
        small_caps,
        hidden,
        spacing,
        scale,
        raise
    );
    out
}

// ---------------------------------------------------------------------------
// Lists
// ---------------------------------------------------------------------------

/// What a list looks like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListKind {
    /// •, ◦, ▪ by level.
    Bullet,
    /// 1., a., i. by level.
    Numbered,
}

fn kind_of(list: &List) -> Option<ListKind> {
    match list.levels.first()?.format {
        NumberFormat::Bullet => Some(ListKind::Bullet),
        NumberFormat::None => None,
        _ => Some(ListKind::Numbered),
    }
}

fn level_for(kind: ListKind, level: usize) -> ListLevel {
    let (format, text) = match kind {
        ListKind::Bullet => (NumberFormat::Bullet, ["•", "◦", "▪"][level % 3].to_owned()),
        ListKind::Numbered => (
            [
                NumberFormat::Decimal,
                NumberFormat::LowerLetter,
                NumberFormat::LowerRoman,
            ][level % 3]
                .clone(),
            format!("%{}.", level + 1),
        ),
    };
    ListLevel {
        format,
        text,
        start: 1,
        restart: None,
        suffix: Suffix::Tab,
        align: Align::Left,
        look: RunPatch::default(),
        indent_left: 720 + 360 * level as Twips,
        first_line: -360,
        legal: false,
        restart_after: None,
        style: None,
    }
}

fn new_list(numbering: &mut Numbering, kind: ListKind) -> u32 {
    let id = numbering.lists.iter().map(|l| l.id).max().unwrap_or(0) + 1;
    let definition = numbering
        .lists
        .iter()
        .map(|l| l.definition)
        .max()
        .map_or(0, |d| d + 1);
    numbering.lists.push(List {
        id,
        definition,
        levels: (0..9).map(|level| level_for(kind, level)).collect(),
    });
    id
}

/// Make the paragraphs the range touches items of a list of `kind`, or with
/// `None` take them out of their lists. A list of the kind that the
/// paragraph before the range is in is continued; otherwise the first list
/// of that kind in the document is used, or a new one is made. Items keep
/// the level they were on; the list's indents go on the paragraph.
pub fn set_list(doc: &mut Document, from: &Pos, to: &Pos, kind: Option<ListKind>) {
    let Some((f, t)) = ends(doc, from, to) else {
        return;
    };
    let paths = paths_between(doc, &f.path, &t.path);
    let Some(kind) = kind else {
        for path in &paths {
            remove_from_list(doc, path);
        }
        doc.renumber();
        return;
    };
    // The list: the one just before, an existing one, a new one.
    let previous = f
        .path
        .steps
        .last()
        .copied()
        .filter(|&i| i > 0)
        .and_then(|i| {
            let mut path = f.path.clone();
            *path.steps.last_mut()? = i - 1;
            doc.paragraph(&path)?.props.list
        })
        .and_then(|r| doc.numbering.get(r.list))
        .filter(|list| kind_of(list) == Some(kind))
        .map(|list| list.id);
    let existing = || {
        doc.numbering
            .lists
            .iter()
            .find(|list| {
                kind_of(list) == Some(kind) && list.levels.iter().all(|l| l.restart.is_none())
            })
            .map(|list| list.id)
    };
    let id = match previous.or_else(existing) {
        Some(id) => id,
        None => new_list(Arc::make_mut(&mut doc.numbering), kind),
    };
    for path in &paths {
        let Some(p) = doc.paragraph(path) else {
            continue;
        };
        let level = p.props.list.map_or(0, |r| r.level);
        let wanted = ListRef { list: id, level };
        let (left, first) = level_indents(doc, wanted);
        if p.props.list == Some(wanted)
            && p.props.indent_left == left
            && p.props.first_line == first
        {
            continue;
        }
        if let Some(p) = doc.paragraph_mut(path) {
            p.props.list = Some(wanted);
            p.props.indent_left = left;
            p.props.first_line = first;
        }
    }
    doc.renumber();
}

/// The indents the list's level gives its items.
fn level_indents(doc: &Document, list: ListRef) -> (Twips, Twips) {
    doc.numbering
        .get(list.list)
        .and_then(|l| l.levels.get(usize::from(list.level)))
        .map_or((0, 0), |level| (level.indent_left, level.first_line))
}

/// Take one paragraph out of its list. Indents that were the list level's go
/// back to the paragraph style's.
fn remove_from_list(doc: &mut Document, path: &Path) {
    let Some(p) = doc.paragraph(path) else {
        return;
    };
    let Some(list) = p.props.list else {
        return;
    };
    let (left, first) = level_indents(doc, list);
    let inherited = p.props.indent_left == left && p.props.first_line == first;
    let (style_left, style_first) = {
        let look = doc.styles.paragraph_look(p.props.style.as_deref()).0;
        (look.indent_left, look.first_line)
    };
    if let Some(p) = doc.paragraph_mut(path) {
        p.props.list = None;
        p.label = None;
        if inherited {
            p.props.indent_left = style_left;
            p.props.first_line = style_first;
        }
    }
}

/// Move list items `delta` levels deeper (negative for shallower), within
/// the levels their list has. Paragraphs that are no list items stay as they
/// are. Each of the left indent and the first-line indent follows the level
/// unless the item has a value of its own (differing from its level's), which
/// is kept: a level change and its reverse restore the paragraph.
pub fn change_level(doc: &mut Document, from: &Pos, to: &Pos, delta: i32) {
    let Some((f, t)) = ends(doc, from, to) else {
        return;
    };
    for path in paths_between(doc, &f.path, &t.path) {
        let Some(list) = doc.paragraph(&path).and_then(|p| p.props.list) else {
            continue;
        };
        let deepest = doc
            .numbering
            .get(list.list)
            .map_or(0, |l| l.levels.len().saturating_sub(1))
            .min(8) as i32;
        let level = (i32::from(list.level) + delta).clamp(0, deepest) as u8;
        if level == list.level {
            continue;
        }
        let wanted = ListRef {
            list: list.list,
            level,
        };
        let (was_left, was_first) = level_indents(doc, list);
        let (left, first) = level_indents(doc, wanted);
        if let Some(p) = doc.paragraph_mut(&path) {
            p.props.list = Some(wanted);
            // An indent the item has of its own (one that is not what its
            // level gives, as `w:ind` on a paragraph is) stays: it wins over
            // the list's in the file format too. So a level change followed
            // by its reverse gives the paragraph back as it was.
            if p.props.indent_left == was_left {
                p.props.indent_left = left;
            }
            if p.props.first_line == was_first {
                p.props.first_line = first;
            }
        }
    }
    doc.renumber();
}

// ---------------------------------------------------------------------------
// Reading ranges, copy and paste
// ---------------------------------------------------------------------------

/// The start and the end of the paragraph `at` is in.
pub fn paragraph_range(doc: &Document, at: &Pos) -> Option<(Pos, Pos)> {
    let p = doc.paragraph(&at.path)?;
    Some((
        Pos::new(at.path.clone(), 0),
        Pos::new(at.path.clone(), p.len()),
    ))
}

/// The text of the range, one paragraph per line. Objects show nothing; a
/// line break inside a paragraph is a line break.
pub fn plain_text(doc: &Document, from: &Pos, to: &Pos) -> String {
    let Some((f, t)) = ends(doc, from, to) else {
        return String::new();
    };
    let mut lines = Vec::new();
    for (path, p) in doc.paragraphs_in(f.path.story) {
        if path < f.path || path > t.path {
            continue;
        }
        let a = if path == f.path { f.offset } else { 0 };
        let b = if path == t.path { t.offset } else { p.len() };
        let text = p.text();
        let b = b.min(text.len());
        let a = a.min(b);
        lines.push(text[a..b].replace(crate::OBJECT, ""));
    }
    lines.join("\n")
}

/// The paragraphs of the range as detached copies, for copying inside the
/// application: the first and last cut to the range. Only the paragraphs of
/// the container the range starts in are taken; tables are left out in this
/// version. Drawings, rubies and page numbers keep the source they were read
/// from: saving the same document can write them again. For another document
/// use [`for_other_document`] on the result first.
pub fn fragment(doc: &Document, from: &Pos, to: &Pos) -> Vec<Block> {
    let Some((f, t)) = ends(doc, from, to) else {
        return Vec::new();
    };
    let n = f.path.steps.len();
    let mut out = Vec::new();
    for (path, p) in doc.paragraphs_in(f.path.story) {
        if path < f.path || path > t.path {
            continue;
        }
        if path.steps.len() != n || path.steps[..n - 1] != f.path.steps[..n - 1] {
            continue;
        }
        let mut copy = (**p).clone();
        if path == t.path {
            remove_range(&mut copy, t.offset, usize::MAX);
        }
        if path == f.path {
            remove_range(&mut copy, 0, f.offset);
        }
        // What only exists as the bytes of a file (a drawing, a ruby, a page
        // number) keeps where it came from, so that pasting it into this
        // document can write those bytes again.
        let kept: Vec<Option<Arc<crate::RunSource>>> = copy
            .runs
            .iter()
            .filter(|r| !matches!(r.kind, Inline::Marker))
            .map(|r| r.source.clone().filter(|_| only_in_file(r)))
            .collect();
        let mut detached = copy.detached();
        for (run, source) in detached.runs.iter_mut().zip(kept) {
            run.source = source;
        }
        out.push(Block::paragraph(detached));
    }
    out
}

/// A run whose content cannot be written again from the model.
fn only_in_file(run: &Run) -> bool {
    matches!(
        run.kind,
        Inline::Drawing(_) | Inline::Ruby(_) | Inline::PageNumber(_)
    )
}

/// Put what [`fragment`] made at `at`; the caret's place after it. One
/// paragraph goes in the text; several split the paragraph at `at`, the first
/// joins the first half, the last the second, the ones between are new
/// paragraphs with their properties. Tables in the fragment are ignored.
pub fn insert_fragment(doc: &mut Document, at: &Pos, blocks: &[Block]) -> Pos {
    let Some(at) = locate(doc, at) else {
        return at.clone();
    };
    let paragraphs: Vec<&Paragraph> = blocks.iter().filter_map(Block::as_paragraph).collect();
    let Some((first, rest)) = paragraphs.split_first() else {
        return at;
    };
    let Some((last, middle)) = rest.split_last() else {
        return insert_runs(doc, &at, &first.runs);
    };
    let second = split_raw(doc, &at, false);
    let mut first_path = second.path.clone();
    if let Some(last) = first_path.steps.last_mut() {
        *last = last.saturating_sub(1);
    }
    let end = doc.paragraph(&first_path).map_or(0, Paragraph::len);
    insert_runs(doc, &Pos::new(first_path.clone(), end), &first.runs);
    // The paragraphs between, after the first half.
    let index = first_path.steps.last().copied().unwrap_or(0) as usize;
    let mut tail_path = second.path.clone();
    // Their base look is what their style gives them where they are now
    // (in a table cell the table style says something too).
    let styles = doc.styles.clone();
    let target = doc
        .paragraph(&first_path)
        .map(|t| (t.props.style.clone(), t.base.clone()));
    if let Some(siblings) = doc.siblings_mut(&first_path) {
        for (k, p) in middle.iter().enumerate() {
            let mut copy = (*p).clone();
            copy.source = None;
            copy.section = None;
            copy.label = None;
            if let Some((style, base)) = &target {
                let old = styles.paragraph_look(style.as_deref()).1;
                let new = styles.paragraph_look(copy.props.style.as_deref()).1;
                let moved = rebased(base, old, new, &styles.default_run);
                rebase_look(&mut copy.mark, &copy.base, &moved);
                copy.base = moved;
            }
            siblings.insert(index + 1 + k, Block::paragraph(copy));
        }
        *tail_path.steps.last_mut().expect("a path has steps") += middle.len() as u32;
    }
    let size: usize = last.runs.iter().map(|r| r.text.len()).sum();
    insert_runs(doc, &Pos::new(tail_path.clone(), 0), &last.runs);
    doc.renumber();
    Pos::new(tail_path, size)
}

/// Runs without a source into the text at `at`.
fn insert_runs(doc: &mut Document, at: &Pos, runs: &[Run]) -> Pos {
    if runs.is_empty() {
        return at.clone();
    }
    let Some(p) = doc.paragraph_mut(&at.path) else {
        return at.clone();
    };
    let offset = snap(p, at.offset, false);
    let index = split_run(p, offset);
    let body = at.path.story.is_body();
    let in_box = at.path.story.is_text_box();
    let runs: Vec<&Run> = runs
        .iter()
        // Outside the body no note is referred to and nothing breaks a page.
        .filter(|run| {
            body || !matches!(
                run.kind,
                Inline::Footnote(_)
                    | Inline::Endnote(_)
                    | Inline::Break(Break::Page | Break::Column)
            )
        })
        // No text box is pasted into a text box (boxes in boxes come from
        // files): it would be a number the boxes after it in the story
        // count by.
        .filter(|run| {
            !in_box
                || !matches!(&run.kind, Inline::Drawing(d)
                    if matches!(d.content, crate::DrawingContent::TextBox(_)))
        })
        .collect();
    let size: usize = runs.iter().map(|r| r.text.len()).sum();
    for (k, run) in runs.iter().enumerate() {
        let mut run = (*run).clone();
        if !only_in_file(&run) {
            run.source = None;
        }
        p.runs.insert(index + k, run);
    }
    merge_runs(p);
    Pos::new(at.path.clone(), offset + size)
}

// ---------------------------------------------------------------------------
// Comparing documents
// ---------------------------------------------------------------------------

/// Two documents have the same content: the same blocks with the same text,
/// kinds, looks and properties, the same tables, sections and lists. Where
/// they were read from (sources) do not matter; neither does how
/// neighbouring markers or neighbouring text runs of the same look are split
/// up. Blocks that are the same `Arc` count as the same without being looked
/// into, which makes comparing a document with an edited copy of itself cost
/// about the blocks that changed.
pub fn same_content(a: &Document, b: &Document) -> bool {
    same_blocks(&a.body.blocks, &b.body.blocks)
        && same_section(&a.last_section, &b.last_section)
        && (Arc::ptr_eq(&a.numbering, &b.numbering) || same_numbering(&a.numbering, &b.numbering))
        && (Arc::ptr_eq(&a.styles, &b.styles) || a.styles == b.styles)
        && a.settings == b.settings
        && a.marginals.len() == b.marginals.len()
        && a.marginals
            .iter()
            .zip(&b.marginals)
            .all(|(x, y)| Arc::ptr_eq(x, y) || same_blocks(&x.blocks, &y.blocks))
        && same_notes(&a.footnotes.notes, &b.footnotes.notes)
        && same_notes(&a.endnotes.notes, &b.endnotes.notes)
        && a.comments == b.comments
        && a.threads == b.threads
}

fn same_notes(a: &[crate::Note], b: &[crate::Note]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| x.id == y.id && same_blocks(&x.blocks, &y.blocks))
}

fn same_numbering(a: &Numbering, b: &Numbering) -> bool {
    a.lists.len() == b.lists.len()
        && a.lists
            .iter()
            .zip(&b.lists)
            .all(|(x, y)| x.id == y.id && x.levels == y.levels)
}

fn same_section(a: &crate::Section, b: &crate::Section) -> bool {
    let strip = |s: &crate::Section| crate::Section {
        source: None,
        was: s.was.clone().filter(|w| !w.rejected),
        ..s.clone()
    };
    strip(a) == strip(b)
}

/// The blocks of two lists have the same content.
pub fn same_blocks(a: &[Block], b: &[Block]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same_block(x, y))
}

fn same_block(a: &Block, b: &Block) -> bool {
    match (a, b) {
        (Block::Paragraph(x), Block::Paragraph(y)) => Arc::ptr_eq(x, y) || same_paragraph(x, y),
        (Block::Table(x), Block::Table(y)) if Arc::ptr_eq(x, y) => true,
        (Block::Table(x), Block::Table(y)) => {
            x.columns == y.columns
                && x.props == y.props
                && x.track.same_open(&y.track)
                && x.rows.len() == y.rows.len()
                && x.rows.iter().zip(&y.rows).all(|(r, s)| {
                    r.height == s.height
                        && r.header == s.header
                        && r.cant_split == s.cant_split
                        && r.grid_before == s.grid_before
                        && r.grid_after == s.grid_after
                        && r.inserted == s.inserted
                        && r.deleted == s.deleted
                        && r.track.same_open(&s.track)
                        && r.cells.len() == s.cells.len()
                        && r.cells.iter().zip(&s.cells).all(|(c, d)| {
                            c.span == d.span
                                && c.merge == d.merge
                                && c.borders == d.borders
                                && c.shading == d.shading
                                && c.margins == d.margins
                                && c.align == d.align
                                && c.track.same_open(&d.track)
                                && same_blocks(&c.blocks, &d.blocks)
                        })
                })
        }
        _ => false,
    }
}

/// A run as comparison sees it: neighbouring markers are one thing, and
/// neighbouring text with one look is one run.
struct Seen<'a> {
    text: String,
    kind: &'a Inline,
    look: Option<&'a RunLook>,
    style: &'a Option<Arc<str>>,
    link: &'a Option<Arc<crate::Link>>,
    annotation: &'a Option<crate::Annotation>,
}

fn seen(p: &Paragraph) -> Vec<Seen<'_>> {
    let mut out: Vec<Seen<'_>> = Vec::new();
    for run in &p.runs {
        if matches!(run.kind, Inline::Marker) {
            // Plain markers run together; an annotated one (a deletion, an
            // end of a comment) is a thing of its own.
            if run.annotation.is_none()
                && out
                    .last()
                    .is_some_and(|s| matches!(s.kind, Inline::Marker) && s.annotation.is_none())
            {
                continue;
            }
            out.push(Seen {
                text: String::new(),
                kind: &run.kind,
                look: None,
                style: &None,
                link: &None,
                annotation: &run.annotation,
            });
            continue;
        }
        if run.text.is_empty() && run.is_text() {
            continue;
        }
        if let Some(last) = out.last_mut()
            && run.is_text()
            && matches!(last.kind, Inline::Text)
            && last.look == Some(&run.look)
            && last.style == &run.style
            && last.link == &run.link
            && same_annotation(last.annotation, &run.annotation)
        {
            last.text.push_str(&run.text);
            continue;
        }
        out.push(Seen {
            text: run.text.clone(),
            kind: &run.kind,
            look: Some(&run.look),
            style: &run.style,
            link: &run.link,
            annotation: &run.annotation,
        });
    }
    out
}

/// The same kind of run; drawings are compared by what they show, and the
/// text boxes in them by their content.
pub(crate) fn same_kind(a: &Inline, b: &Inline) -> bool {
    match (a, b) {
        (Inline::Drawing(x), Inline::Drawing(y)) => {
            x.size == y.size
                && x.float == y.float
                && x.alt == y.alt
                && match (&x.content, &y.content) {
                    (crate::DrawingContent::TextBox(p), crate::DrawingContent::TextBox(q)) => {
                        p.fill == q.fill
                            && p.line == q.line
                            && p.insets == q.insets
                            && same_blocks(&p.blocks, &q.blocks)
                    }
                    (crate::DrawingContent::Graphic(p), crate::DrawingContent::Graphic(q)) => {
                        same_graphic(p, q)
                    }
                    (p, q) => p == q,
                }
        }
        _ => a == b,
    }
}

/// The same graphic; the text in shapes by its content (the byte ranges of
/// the runs change with the part they are read from).
fn same_graphic(a: &crate::Graphic, b: &crate::Graphic) -> bool {
    use crate::Graphic;
    match (a, b) {
        (Graphic::Group { group: p, xform: x }, Graphic::Group { group: q, xform: y }) => {
            x == y && same_group(p, q)
        }
        (p, q) => p == q,
    }
}

fn same_group(a: &crate::graphic::Group, b: &crate::graphic::Group) -> bool {
    use crate::graphic::Node;
    a.child_off == b.child_off
        && a.child_ext == b.child_ext
        && a.children.len() == b.children.len()
        && a.children.iter().zip(&b.children).all(|(c, d)| {
            c.frame == d.frame
                && c.xform == d.xform
                && match (&c.node, &d.node) {
                    (Node::Shape { look: l, text: t }, Node::Shape { look: m, text: u }) => {
                        l == m
                            && match (t, u) {
                                (Some(t), Some(u)) => {
                                    t.insets == u.insets
                                        && t.anchor == u.anchor
                                        && t.frame == u.frame
                                        && same_blocks(&t.blocks, &u.blocks)
                                }
                                (None, None) => true,
                                _ => false,
                            }
                    }
                    (Node::Group(p), Node::Group(q)) => same_group(p, q),
                    (p, q) => p == q,
                }
        })
}

/// The same annotation; the looks of the text a deletion holds are not
/// compared (they follow the paragraph's base look).
fn same_annotation(a: &Option<crate::Annotation>, b: &Option<crate::Annotation>) -> bool {
    match (a, b) {
        (Some(crate::Annotation::Deleted(x)), Some(crate::Annotation::Deleted(y))) => {
            Arc::ptr_eq(x, y) || x.same_text(y)
        }
        _ => a == b,
    }
}

fn same_paragraph(a: &Paragraph, b: &Paragraph) -> bool {
    if a.props != b.props
        || a.base != b.base
        || a.mark != b.mark
        || a.label != b.label
        || a.changes != b.changes
        || a.section.is_some() != b.section.is_some()
    {
        return false;
    }
    if let (Some(x), Some(y)) = (&a.section, &b.section)
        && !same_section(x, y)
    {
        return false;
    }
    let (x, y) = (seen(a), seen(b));
    x.len() == y.len()
        && x.iter().zip(&y).all(|(m, n)| {
            m.text == n.text
                && same_kind(m.kind, n.kind)
                && m.look == n.look
                && m.style == n.style
                && m.link == n.link
                && same_annotation(m.annotation, n.annotation)
        })
}

// ---------------------------------------------------------------------------
// Undo and redo
// ---------------------------------------------------------------------------

/// What kind of step an edit was, for steps that run together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepKind {
    /// Typing a character: following steps of this kind are one undo step.
    Typing,
    /// Backspace, one character at a time.
    DeleteBackward,
    /// Delete, one character at a time.
    DeleteForward,
}

#[derive(Clone, Debug)]
struct Step {
    /// The document and selection to go back to.
    restore: Document,
    restore_selection: Selection,
    /// The selection on the other side of the step.
    other_selection: Selection,
    kind: Option<StepKind>,
}

/// Undo and redo by keeping earlier documents (cloning a document is cheap:
/// the blocks are shared) with the selection before and after each step.
#[derive(Clone, Debug)]
pub struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
    limit: usize,
}

impl Default for History {
    fn default() -> Self {
        Self::new(200)
    }
}

impl History {
    /// A history that keeps at most `limit` steps (at least one).
    pub fn new(limit: usize) -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            limit: limit.max(1),
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// How many steps undo goes back.
    pub fn depth(&self) -> usize {
        self.undo.len()
    }

    /// Note an edit that has been made: `before` is the document as it was,
    /// with the selection then and the selection now. A step of the same
    /// `kind` (typing, single deletions) as the one before it, which began
    /// where that one ended, joins it. Redo is dropped.
    pub fn record(
        &mut self,
        before: &Document,
        selection_before: &Selection,
        selection_after: &Selection,
        kind: Option<StepKind>,
    ) {
        self.redo.clear();
        if let Some(last) = self.undo.last_mut()
            && kind.is_some()
            && last.kind == kind
            && last.other_selection == *selection_before
        {
            last.other_selection = selection_after.clone();
            return;
        }
        self.undo.push(Step {
            restore: before.clone(),
            restore_selection: selection_before.clone(),
            other_selection: selection_after.clone(),
            kind,
        });
        if self.undo.len() > self.limit {
            self.undo.remove(0);
        }
    }

    /// Stop the next step joining the last one (the caret moved, a pause).
    pub fn seal(&mut self) {
        if let Some(last) = self.undo.last_mut() {
            last.kind = None;
        }
    }

    /// Go back one step: `current` is the document now. Gives the document
    /// and selection to restore.
    pub fn undo(&mut self, current: &Document) -> Option<(Document, Selection)> {
        let step = self.undo.pop()?;
        self.redo.push(Step {
            restore: current.clone(),
            restore_selection: step.other_selection.clone(),
            other_selection: step.restore_selection.clone(),
            kind: None,
        });
        Some((step.restore, step.restore_selection))
    }

    /// Go forward one step that was undone.
    pub fn redo(&mut self, current: &Document) -> Option<(Document, Selection)> {
        let step = self.redo.pop()?;
        self.undo.push(Step {
            restore: current.clone(),
            restore_selection: step.other_selection.clone(),
            other_selection: step.restore_selection.clone(),
            kind: None,
        });
        Some((step.restore, step.restore_selection))
    }
}

pub mod bookmark;
pub mod char_style;
mod clear;
mod comment;
mod foreign;
mod link;
pub mod list;
pub mod list_levels;
mod marginal;
mod page;
mod page_number;
mod para;
pub mod para_border;
mod picture;
pub mod record;
mod record_cells;
mod record_format;
mod record_link;
mod record_page;
mod record_shape;
mod record_table;
mod record_table_delete;
mod shapes;
mod story;
pub mod style;
mod table;
mod tabs;
mod text_box;
pub mod toc;
mod track;
mod track_section;
mod track_shape;
pub use track_shape::nearest_pos;
mod track_table;
mod track_whole;

#[cfg(test)]
mod bookmark_lead_tests;
#[cfg(test)]
mod bookmark_tests;
#[cfg(test)]
mod char_style_tests;
#[cfg(test)]
mod comment_thread_tests;
#[cfg(test)]
mod dialog_tests;
#[cfg(test)]
mod foreign_tests;
#[cfg(test)]
mod list_levels_tests;
#[cfg(test)]
mod marginal_tests;
#[cfg(test)]
mod page_tests;
#[cfg(test)]
mod record_format_tests;
#[cfg(test)]
mod record_object_tests;
#[cfg(test)]
mod record_page_tests;
#[cfg(test)]
mod record_shape_tests;
#[cfg(test)]
mod record_table_tests;
#[cfg(test)]
mod record_tests;
#[cfg(test)]
mod seam_box_tests;
#[cfg(test)]
mod seam_tests;
#[cfg(test)]
mod story_tests;
#[cfg(test)]
mod style_tests;
#[cfg(test)]
mod table_notes_tests;
#[cfg(test)]
mod table_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod text_box_tests;
#[cfg(test)]
mod toc_tests;
#[cfg(test)]
mod track_tests;
