//! Making a change to a document: every `WriterOp`, checked, applied to the
//! blocks and to their ids together, and what it did written down for the
//! rest of the server (the patch, undo, moving later changes through it).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use aster_writer::edit::{self, ListKind};
use aster_writer::{
    Block, Break, Document, Inline, Link, Paragraph, Path, Pos, Rgba, RunPatch, StyleKind, Table,
    Underline, UnderlineStyle, VertAlign,
};

use super::ids::{Id, IdNode, Ids, with_container};
use super::wire::{
    ListChoice, LookPatch, NewBlock, ParaPatch, Place, TableDo, Va, ViewAlign, WriterOp,
};
use crate::error::{ApiError, ApiResult, Kind, reason};
use crate::protocol::TextEdit;
use crate::text::units::{byte_offsets, utf16_len};

/// The most UTF-16 units a paragraph holds.
pub const MAX_PARA_UNITS: usize = 100_000;
/// The most blocks the body of a document holds.
pub const MAX_BODY_BLOCKS: usize = 50_000;

/// The document and its ids, which change together.
#[derive(Clone)]
pub struct Work {
    pub doc: Document,
    pub ids: Ids,
}

impl Work {
    /// The ids have the shape of the blocks. Checked after every change in
    /// debug builds and by the tests.
    pub fn same_shape(&self) -> bool {
        self.ids.matches(&self.doc.body.blocks)
    }

    pub fn steps_of(&self, id: &str) -> ApiResult<Vec<u32>> {
        self.ids
            .find(id)
            .ok_or_else(|| ApiError::conflict(format!("the block {id} is not there")))
    }

    fn paragraph(&self, id: &str) -> ApiResult<(Vec<u32>, Path, Arc<Paragraph>)> {
        let steps = self.steps_of(id)?;
        let path = Path::from(steps.clone());
        match self.doc.block(&path) {
            Some(Block::Paragraph(p)) => Ok((steps, path, p.clone())),
            Some(Block::Table(_)) => Err(wrong_block(id)),
            None => Err(ApiError::conflict(format!("the block {id} is not there"))),
        }
    }
}

pub fn wrong_block(id: &str) -> ApiError {
    ApiError::invalid_op(
        reason::WRONG_BLOCK,
        format!("the block {id} is not of the kind this change is for"),
    )
}

pub fn out_of_range(why: &str) -> ApiError {
    ApiError::invalid_op(reason::OUT_OF_RANGE, why.to_owned())
}

fn too_large(why: &str) -> ApiError {
    ApiError::new(Kind::TooLarge, why.to_owned())
}

/// What a change did to a paragraph's text, for those that come after it.
#[derive(Clone, Debug, PartialEq)]
pub enum Ev {
    Edits(Vec<TextEdit>),
    /// The next paragraph was joined onto the end: this many units.
    Append(usize),
}

/// The state of a top-level block before a change, to put back on undo.
#[derive(Clone, Debug)]
pub struct Saved {
    pub id: Id,
    /// `None`: the block did not exist.
    pub state: Option<(Block, IdNode)>,
    /// Where it was: the index in the body.
    pub pos: usize,
    /// The block it stood after (before the change).
    pub after: Option<Id>,
}

/// What a change did.
#[derive(Default)]
pub struct Rec {
    /// Ids the change names, and the top-level blocks they are in.
    pub names: HashSet<Id>,
    /// Paragraphs that were cut in two.
    pub hard: HashSet<Id>,
    /// Tables whose rows or columns changed.
    pub tables: HashSet<Id>,
    /// Every id that was taken away.
    pub removed: HashSet<Id>,
    pub events: Vec<(Id, Ev)>,
    pub saved: Vec<Saved>,
    pub created: HashSet<Id>,
    /// Top-level ids as they were before the change (structural changes).
    pre_top: Option<HashMap<Id, usize>>,
    pre_order: Vec<Id>,
    seen: HashSet<Id>,
}

impl Rec {
    pub fn new(work: &Work, op: &WriterOp) -> Self {
        let structural = op.members().iter().any(|m| {
            matches!(
                m,
                WriterOp::Split { .. }
                    | WriterOp::Join { .. }
                    | WriterOp::Add { .. }
                    | WriterOp::Remove { .. }
            )
        });
        let mut rec = Rec::default();
        if structural {
            rec.pre_order = work.ids.body.iter().map(|n| n.id().clone()).collect();
            rec.pre_top = Some(
                rec.pre_order
                    .iter()
                    .cloned()
                    .enumerate()
                    .map(|(i, id)| (id, i))
                    .collect(),
            );
        }
        rec
    }

    /// Note that the block `id` is about to change: its top-level block's
    /// state is saved the first time.
    pub fn touch(&mut self, work: &Work, id: &str) {
        let Some(steps) = work.ids.find(id) else {
            return;
        };
        // Everything on the way down is named.
        for n in 1..=steps.len() {
            if (n == 1 || (n - 1) % 3 == 1)
                && let Some(node) = work.ids.node(&steps[..n])
            {
                self.names.insert(node.id().clone());
            }
        }
        let top = steps[0] as usize;
        let Some(node) = work.ids.body.get(top) else {
            return;
        };
        let top_id = node.id().clone();
        if self.seen.contains(&top_id) || self.created.contains(&top_id) {
            return;
        }
        self.seen.insert(top_id.clone());
        let (pos, after) = match &self.pre_top {
            Some(pre) => match pre.get(&top_id) {
                Some(&i) => (i, i.checked_sub(1).map(|j| self.pre_order[j].clone())),
                None => (top, None),
            },
            None => (
                top,
                top.checked_sub(1).map(|j| work.ids.body[j].id().clone()),
            ),
        };
        self.saved.push(Saved {
            id: top_id,
            state: Some((work.doc.body.blocks[top].clone(), node.clone())),
            pos,
            after,
        });
    }

    /// Note that `id` is named, with the blocks it is inside, without
    /// saving anything.
    pub fn name(&mut self, work: &Work, id: &str) {
        let Some(steps) = work.ids.find(id) else {
            return;
        };
        for n in 1..=steps.len() {
            if (n == 1 || (n - 1) % 3 == 1)
                && let Some(node) = work.ids.node(&steps[..n])
            {
                self.names.insert(node.id().clone());
            }
        }
    }

    /// Note that a new top-level block was made.
    fn created_top(&mut self, id: &Id) {
        self.created.insert(id.clone());
        self.names.insert(id.clone());
        self.saved.push(Saved {
            id: id.clone(),
            state: None,
            pos: usize::MAX,
            after: None,
        });
    }
}

// --- Static checks ---

/// A made-up id of a client: `n` and 12 or more of `[A-Za-z0-9]`, 40 at
/// most.
pub fn client_id_ok(id: &str) -> bool {
    id.len() >= 13
        && id.len() <= 40
        && id.starts_with('n')
        && id[1..].bytes().all(|b| b.is_ascii_alphanumeric())
}

fn hex_color(text: &str) -> Option<Rgba> {
    let digits = text.strip_prefix('#')?;
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(digits, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8, 255])
}

pub fn check_link(url: &str) -> ApiResult<()> {
    let lower = url.to_ascii_lowercase();
    if url.chars().count() > 2000
        || !["http:", "https:", "mailto:"]
            .iter()
            .any(|scheme| lower.starts_with(scheme))
    {
        return Err(ApiError::invalid_op(
            reason::BAD_LINK,
            "a link is http:, https: or mailto: and at most 2,000 characters",
        ));
    }
    Ok(())
}

fn check_look(set: &LookPatch) -> ApiResult<()> {
    if set.is_empty() {
        return Err(ApiError::params("a look change sets at least one thing"));
    }
    for color in [&set.color, &set.bg].into_iter().flatten().flatten() {
        if hex_color(color).is_none() {
            return Err(ApiError::params("a colour is \"#rrggbb\""));
        }
    }
    if let Some(size) = set.size
        && !((1.0..=400.0).contains(&size) && (size * 2.0).fract() == 0.0)
    {
        return Err(ApiError::params("a size is 1 to 400 points, in halves"));
    }
    if let Some(font) = &set.font
        && !(1..=64).contains(&font.chars().count())
    {
        return Err(ApiError::params("a font name is 1 to 64 characters"));
    }
    if let Some(Some(url)) = &set.link {
        check_link(url)?;
    }
    Ok(())
}

/// Text a paragraph may be given: no carriage return, NUL, object
/// character or other control character but tab and line feed.
pub fn check_text(text: &str) -> ApiResult<()> {
    if text.chars().any(|c| {
        (c.is_control() && c != '\t' && c != '\n')
            || matches!(c, '\u{FFFC}' | '\u{FFFE}' | '\u{FFFF}')
    }) {
        return Err(ApiError::invalid_op(
            reason::BAD_TEXT,
            "inserted text holds a control character other than tab and line feed, or an object character",
        ));
    }
    Ok(())
}

/// Everything about a change that can be checked without the document.
pub fn validate(op: &WriterOp, nested: bool) -> ApiResult<()> {
    let ids_ok = |n: usize, most: usize| -> ApiResult<()> {
        if n == 0 || n > most {
            Err(ApiError::params(format!("1 to {most} blocks are named")))
        } else {
            Ok(())
        }
    };
    match op {
        WriterOp::Text { edits, .. } => {
            crate::text::check_edits(edits).map_err(crate::text::TextError::into_api)?;
            for edit in edits {
                check_text(&edit.ins)?;
            }
        }
        WriterOp::Look { from, to, set, .. } => {
            check_look(set)?;
            if from >= to {
                return Err(out_of_range(
                    "a range runs from a smaller to a larger place",
                ));
            }
        }
        WriterOp::Para { blocks, set } => {
            ids_ok(blocks.len(), 2000)?;
            if set.is_empty() {
                return Err(ApiError::params(
                    "a paragraph change sets at least one thing",
                ));
            }
            if set.level.is_some_and(|l| l != 1 && l != -1) {
                return Err(ApiError::params("level is 1 or -1"));
            }
        }
        WriterOp::Split { id, .. } => {
            if !client_id_ok(id) {
                return Err(ApiError::invalid_op(
                    reason::BAD_ID,
                    "not an id of the form a client makes",
                ));
            }
        }
        WriterOp::Join { .. } => {}
        WriterOp::Add { blocks, .. } => {
            ids_ok(blocks.len(), 500)?;
            for block in blocks {
                if !client_id_ok(block.id()) {
                    return Err(ApiError::invalid_op(
                        reason::BAD_ID,
                        "not an id of the form a client makes",
                    ));
                }
                match block {
                    NewBlock::Para { text, look, .. } => {
                        if let Some(text) = text {
                            check_text(text)?;
                            if utf16_len(text) > MAX_PARA_UNITS {
                                return Err(too_large("a paragraph holds at most 100,000 units"));
                            }
                        }
                        if let Some(look) = look {
                            check_look(look)?;
                        }
                    }
                    NewBlock::Table { rows, cols, .. } => {
                        if !(1..=200).contains(rows) || !(1..=30).contains(cols) {
                            return Err(ApiError::params(
                                "a new table is 1 to 200 rows by 1 to 30 columns",
                            ));
                        }
                    }
                }
            }
        }
        WriterOp::Remove { blocks } => ids_ok(blocks.len(), 2000)?,
        WriterOp::Rows { count, .. } | WriterOp::Columns { count, .. } => {
            if !(1..=100).contains(count) {
                return Err(ApiError::params("count is 1 to 100"));
            }
        }
        WriterOp::Batch { ops } => {
            if nested {
                return Err(ApiError::params("a batch holds no batch"));
            }
            ids_ok(ops.len(), 500)?;
            for op in ops {
                validate(op, true)?;
            }
        }
    }
    Ok(())
}

// --- Applying ---

/// Apply `op` to `work`, writing down what it did in `rec`. `reserved` are
/// the ids an undo list can still bring back.
pub fn apply(
    work: &mut Work,
    op: &WriterOp,
    rec: &mut Rec,
    reserved: &HashSet<Id>,
) -> ApiResult<()> {
    match op {
        WriterOp::Batch { ops } => {
            for op in ops {
                apply_one(work, op, rec, reserved)?;
            }
        }
        other => apply_one(work, other, rec, reserved)?,
    }
    debug_assert!(work.same_shape(), "ids and blocks differ in shape");
    if !work.same_shape() {
        return Err(ApiError::internal("the ids lost the shape of the blocks"));
    }
    Ok(())
}

fn free(work: &Work, reserved: &HashSet<Id>, id: &str) -> ApiResult<()> {
    if work.ids.find(id).is_some() || reserved.contains(id) {
        return Err(ApiError::invalid_op(
            reason::ID_TAKEN,
            format!("the id {id} is in use"),
        ));
    }
    Ok(())
}

fn apply_one(
    work: &mut Work,
    op: &WriterOp,
    rec: &mut Rec,
    reserved: &HashSet<Id>,
) -> ApiResult<()> {
    match op {
        WriterOp::Text { block, edits } => text(work, rec, block, edits),
        WriterOp::Look {
            block,
            from,
            to,
            set,
        } => look(work, rec, block, *from, *to, set),
        WriterOp::Para { blocks, set } => para(work, rec, blocks, set),
        WriterOp::Split { block, at, id } => split(work, rec, reserved, block, *at, id),
        WriterOp::Join { block, next } => join(work, rec, block, next),
        WriterOp::Add { at, blocks } => add(work, rec, reserved, at, blocks),
        WriterOp::Remove { blocks } => remove(work, rec, blocks),
        WriterOp::Rows {
            table,
            at,
            count,
            action,
        } => rows(work, rec, table, *at, *count, *action),
        WriterOp::Columns {
            table,
            at,
            count,
            action,
        } => columns(work, rec, table, *at, *count, *action),
        WriterOp::Batch { .. } => Err(ApiError::params("a batch holds no batch")),
    }
}

// --- text ---

/// The link of the text just before `at` and of the text at `at`.
fn links_around(p: &Paragraph, at: usize) -> (Option<Arc<Link>>, Option<Arc<Link>>) {
    let (mut left, mut right) = (None, None);
    let mut start = 0;
    for run in &p.runs {
        let end = start + run.text.len();
        if run.text.is_empty() {
            continue;
        }
        if start < at && at <= end {
            left = run.link.clone();
        }
        if start <= at && at < end {
            right = run.link.clone();
        }
        start = end;
    }
    (left, right)
}

/// Put `text` (with `\t` and `\n`, a line break) at byte `at` of the
/// paragraph at `path`. The new text is part of a link only when the text
/// on both sides is part of that link.
fn put_text(doc: &mut Document, path: &Path, at: usize, text: &str) {
    let (left, right) = doc
        .paragraph(path)
        .map(|p| links_around(p, at))
        .unwrap_or((None, None));
    let mut pos = Pos::new(path.clone(), at);
    for (i, piece) in text.split('\n').enumerate() {
        if i > 0 {
            pos = edit::insert_break(doc, &pos, Break::Line);
        }
        if !piece.is_empty() {
            pos = edit::insert_text(doc, &pos, piece, None);
        }
    }
    if !(left.is_some() && left == right) {
        edit::set_link(doc, &Pos::new(path.clone(), at), &pos, None);
    }
}

/// Byte ranges of the runs that are taken or left whole.
fn whole_runs(p: &Paragraph) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = 0;
    for run in &p.runs {
        let end = start + run.text.len();
        if matches!(run.kind, Inline::PageNumber(_) | Inline::Ruby(_)) && end - start > 1 {
            out.push((start, end));
        }
        start = end;
    }
    out
}

fn text(work: &mut Work, rec: &mut Rec, id: &str, edits: &[TextEdit]) -> ApiResult<()> {
    let (_, path, p) = work.paragraph(id)?;
    if edits.is_empty() {
        return Ok(());
    }
    let content = p.text();
    let units = utf16_len(&content);
    let mut places = Vec::with_capacity(edits.len() * 2);
    let mut new_units = units as i128;
    for edit in edits {
        let end = edit
            .at
            .checked_add(edit.del)
            .ok_or_else(|| out_of_range("an edit reaches past the paragraph"))?;
        places.push(edit.at as usize);
        places.push(end as usize);
        new_units += utf16_len(&edit.ins) as i128 - edit.del as i128;
    }
    let bytes = byte_offsets(&content, &places)
        .map_err(|_| out_of_range("an edit reaches past the paragraph or cuts a surrogate pair"))?;
    let whole = whole_runs(&p);
    if bytes
        .iter()
        .any(|b| whole.iter().any(|(s, e)| s < b && b < e))
    {
        return Err(out_of_range("an edit cuts a page number or a ruby text"));
    }
    if new_units > MAX_PARA_UNITS as i128 {
        return Err(too_large("a paragraph holds at most 100,000 units"));
    }
    rec.touch(work, id);
    for (i, edit) in edits.iter().enumerate().rev() {
        let (b0, b1) = (bytes[2 * i], bytes[2 * i + 1]);
        if b1 > b0 {
            edit::delete(
                &mut work.doc,
                &Pos::new(path.clone(), b0),
                &Pos::new(path.clone(), b1),
            );
        }
        if !edit.ins.is_empty() {
            put_text(&mut work.doc, &path, b0, &edit.ins);
        }
    }
    rec.events.push((Arc::from(id), Ev::Edits(edits.to_vec())));
    Ok(())
}

// --- look ---

fn run_patch(set: &LookPatch) -> RunPatch {
    let mut patch = RunPatch {
        bold: set.b,
        italic: set.i,
        underline: set.u.map(|on| {
            on.then_some(Underline {
                style: UnderlineStyle::Single,
                color: None,
            })
        }),
        ..RunPatch::default()
    };
    match set.s {
        Some(true) => patch.strike = Some(true),
        Some(false) => patch.double_strike = Some(false),
        None => {}
    }
    match &set.va {
        Some(Some(Va::Sup)) => patch.superscript = Some(true),
        Some(Some(Va::Sub)) => patch.subscript = Some(true),
        Some(None) => patch.position = Some(VertAlign::Baseline),
        None => {}
    }
    if let Some(color) = &set.color {
        patch.color = Some(color.as_deref().and_then(hex_color));
    }
    if let Some(bg) = &set.bg {
        patch.highlight = Some(bg.as_deref().and_then(hex_color));
    }
    if let Some(size) = set.size {
        patch.size = Some(size as f32);
    }
    if let Some(font) = &set.font {
        let name: Arc<str> = Arc::from(font.as_str());
        patch.font = Some(Some(name.clone()));
        patch.east_asian_font = Some(Some(name));
    }
    patch
}

/// Change the look of bytes `b0..b1` of the paragraph at `path`.
fn set_look(doc: &mut Document, path: &Path, b0: usize, b1: usize, set: &LookPatch) {
    let (from, to) = (Pos::new(path.clone(), b0), Pos::new(path.clone(), b1));
    if set.clear == Some(true) {
        edit::clear_formatting(doc, &from, &to);
    }
    let patch = run_patch(set);
    if !patch.is_empty() {
        edit::apply_run_patch(doc, &from, &to, &patch);
    }
    if let Some(link) = &set.link {
        let link = link.as_ref().map(|target| Link {
            target: target.clone(),
            tooltip: None,
        });
        edit::set_link(doc, &from, &to, link);
    }
}

fn look(
    work: &mut Work,
    rec: &mut Rec,
    id: &str,
    from: u64,
    to: u64,
    set: &LookPatch,
) -> ApiResult<()> {
    let (_, path, p) = work.paragraph(id)?;
    let content = p.text();
    if from > to {
        return Err(out_of_range(
            "a range runs from a smaller to a larger place",
        ));
    }
    let bytes = byte_offsets(&content, &[from as usize, to as usize])
        .map_err(|_| out_of_range("a range reaches past the paragraph or cuts a surrogate pair"))?;
    if from == to {
        // A range that moving left empty: nothing to do.
        return Ok(());
    }
    rec.touch(work, id);
    set_look(&mut work.doc, &path, bytes[0], bytes[1], set);
    Ok(())
}

// --- para ---

fn align_of(align: ViewAlign) -> aster_writer::Align {
    match align {
        ViewAlign::Left => aster_writer::Align::Left,
        ViewAlign::Center => aster_writer::Align::Center,
        ViewAlign::Right => aster_writer::Align::Right,
        ViewAlign::Justify => aster_writer::Align::Justify,
    }
}

fn check_style(doc: &Document, style: &str) -> ApiResult<()> {
    if doc
        .styles
        .get(style)
        .is_some_and(|s| s.kind == StyleKind::Paragraph)
    {
        Ok(())
    } else {
        Err(ApiError::invalid_op(
            reason::BAD_STYLE,
            format!("the document has no paragraph style {style}"),
        ))
    }
}

fn para(work: &mut Work, rec: &mut Rec, blocks: &[String], set: &ParaPatch) -> ApiResult<()> {
    if let Some(style) = &set.style {
        check_style(&work.doc, style)?;
    }
    // The ones that are there, in document order.
    let mut found: Vec<(Vec<u32>, String)> = Vec::new();
    let mut seen = HashSet::new();
    for id in blocks {
        if !seen.insert(id.as_str()) {
            continue;
        }
        let Some(steps) = work.ids.find(id) else {
            continue;
        };
        if !matches!(
            work.doc.block(&Path::from(steps.clone())),
            Some(Block::Paragraph(_))
        ) {
            return Err(wrong_block(id));
        }
        found.push((steps, id.clone()));
    }
    found.sort();
    for (steps, id) in found {
        rec.touch(work, &id);
        let path = Path::from(steps);
        let at = Pos::new(path.clone(), 0);
        let doc = &mut work.doc;
        if let Some(style) = &set.style {
            edit::set_style(doc, &at, &at, style);
        }
        if let Some(align) = set.align {
            edit::set_align(doc, &at, &at, align_of(align));
        }
        if let Some(list) = &set.list {
            let kind = list.map(|choice| match choice {
                ListChoice::Bullet => ListKind::Bullet,
                ListChoice::Number => ListKind::Numbered,
            });
            edit::set_list(doc, &at, &at, kind);
        }
        if let Some(delta) = set.level {
            if doc.paragraph(&path).is_some_and(|p| p.props.list.is_some()) {
                edit::change_level(doc, &at, &at, delta);
            } else {
                edit::change_indent(doc, &at, &at, delta);
            }
        }
        if let Some(on) = set.page_break {
            edit::set_page_break_before(doc, &at, &at, on);
        }
    }
    Ok(())
}

// --- split and join ---

fn count_in(work: &Work, path: &Path) -> usize {
    work.doc.siblings(path).map_or(0, <[Block]>::len)
}

fn split(
    work: &mut Work,
    rec: &mut Rec,
    reserved: &HashSet<Id>,
    id: &str,
    at: u64,
    new_id: &str,
) -> ApiResult<()> {
    free(work, reserved, new_id)?;
    let (steps, path, p) = work.paragraph(id)?;
    let content = p.text();
    let byte = byte_offsets(&content, &[at as usize])
        .map_err(|_| out_of_range("a place reaches past the paragraph or cuts a surrogate pair"))?
        [0];
    if steps.len() == 1 && work.doc.body.blocks.len() >= MAX_BODY_BLOCKS {
        return Err(too_large("a document holds at most 50,000 blocks"));
    }
    if whole_runs(&p).iter().any(|(s, e)| *s < byte && byte < *e) {
        return Err(out_of_range("a place cuts a page number or a ruby text"));
    }
    rec.touch(work, id);
    let before = count_in(work, &path);
    // Return in an empty list paragraph leaves the list in the editor; here
    // the block is always made, so a character holds the paragraph open.
    let hold = p.is_empty() && p.props.list.is_some();
    if hold {
        edit::insert_text(&mut work.doc, &Pos::new(path.clone(), 0), "x", None);
    }
    let byte = if hold { 0 } else { byte };
    edit::split_paragraph(&mut work.doc, &Pos::new(path.clone(), byte));
    let mut next = steps.clone();
    *next.last_mut().expect("steps") += 1;
    let next_path = Path::from(next.clone());
    if hold {
        edit::delete(
            &mut work.doc,
            &Pos::new(next_path.clone(), 0),
            &Pos::new(next_path.clone(), 1),
        );
    }
    if count_in(work, &path) != before + 1 {
        return Err(ApiError::internal("a paragraph did not split"));
    }
    work.doc.renumber();
    let new: Id = Arc::from(new_id);
    work.ids.insert_at(&next, IdNode::Para(new.clone()));
    rec.hard.insert(Arc::from(id));
    if next.len() == 1 {
        rec.created_top(&new);
    }
    Ok(())
}

fn join(work: &mut Work, rec: &mut Rec, id: &str, next_id: &str) -> ApiResult<()> {
    let (steps, path, p) = work.paragraph(id)?;
    let (next_steps, next_path, n) = work.paragraph(next_id)?;
    let mut want = steps.clone();
    *want.last_mut().expect("steps") += 1;
    if next_steps != want {
        return Err(ApiError::conflict("the next paragraph is not right after"));
    }
    let n_units = utf16_len(&n.text());
    if utf16_len(&p.text()) + n_units > MAX_PARA_UNITS {
        return Err(too_large("a paragraph holds at most 100,000 units"));
    }
    rec.touch(work, id);
    rec.touch(work, next_id);
    let before = count_in(work, &path);
    edit::delete(
        &mut work.doc,
        &Pos::new(path.clone(), p.len()),
        &Pos::new(next_path, 0),
    );
    if count_in(work, &path) + 1 != before {
        return Err(ApiError::internal("paragraphs did not join"));
    }
    work.ids.remove_at(&next_steps);
    work.doc.renumber();
    rec.removed.insert(Arc::from(next_id));
    rec.events.push((Arc::from(id), Ev::Append(n_units)));
    Ok(())
}

// --- add ---

fn blank_paragraph(doc: &Document) -> Paragraph {
    let (props, base) = doc.styles.paragraph_look(None);
    Paragraph {
        props: props.clone(),
        base: base.clone(),
        mark: base.clone(),
        ..Paragraph::default()
    }
}

/// A table of `rows` by `cols` cells made by the editor's own rules.
fn make_table(doc: &Document, rows: usize, cols: usize) -> ApiResult<Table> {
    let mut scratch = Document {
        styles: doc.styles.clone(),
        numbering: doc.numbering.clone(),
        table_styles: doc.table_styles.clone(),
        settings: doc.settings.clone(),
        last_section: doc.last_section.clone(),
        ..Document::default()
    };
    scratch.body.blocks = vec![Block::paragraph(blank_paragraph(doc))];
    let at = Pos::new(Path::body(0), 0);
    let width = edit::available_width(&scratch, &at);
    edit::insert_table(&mut scratch, &at, rows, cols, width);
    match scratch.body.blocks.first() {
        Some(Block::Table(table)) => Ok((**table).clone()),
        _ => Err(ApiError::internal("a table was not made")),
    }
}

/// The nodes of a table's blocks: a new paragraph id in every cell.
fn table_nodes(ids: &mut Ids, id: Id, table: &Table) -> IdNode {
    IdNode::Table(
        id,
        table
            .rows
            .iter()
            .map(|row| {
                row.cells
                    .iter()
                    .map(|cell| {
                        cell.blocks
                            .iter()
                            .map(|_| IdNode::Para(ids.make()))
                            .collect()
                    })
                    .collect()
            })
            .collect(),
    )
}

/// In the container the block at `steps` is in: no two tables side by side
/// and no table last (Word reads two tables with nothing between as one,
/// and wants a paragraph after the last), by putting empty paragraphs in.
fn fix_container(work: &mut Work, rec: &mut Rec, steps: &[u32]) {
    let styles = work.doc.styles.clone();
    let blank = Paragraph {
        props: styles.paragraph_look(None).0.clone(),
        base: styles.paragraph_look(None).1.clone(),
        mark: styles.paragraph_look(None).1.clone(),
        ..Paragraph::default()
    };
    let Ids { body, next } = &mut work.ids;
    let top = steps.len() == 1;
    let made = with_container(
        &mut work.doc.body.blocks,
        body,
        steps,
        &mut |blocks, nodes, _| {
            let mut made = Vec::new();
            let mut j = 0;
            while j < blocks.len() {
                let table = matches!(blocks[j], Block::Table(_));
                let needs =
                    table && (j + 1 == blocks.len() || matches!(blocks[j + 1], Block::Table(_)));
                if needs {
                    let id: Id = Arc::from(format!("b{next}"));
                    *next += 1;
                    blocks.insert(j + 1, Block::paragraph(blank.clone()));
                    nodes.insert(j + 1, IdNode::Para(id.clone()));
                    made.push(id);
                    j += 1;
                }
                j += 1;
            }
            made
        },
    )
    .unwrap_or_default();
    if top {
        for id in made {
            rec.created_top(&id);
        }
    }
}

fn add(
    work: &mut Work,
    rec: &mut Rec,
    reserved: &HashSet<Id>,
    at: &Place,
    blocks: &[NewBlock],
) -> ApiResult<()> {
    let (anchor, after) = match at {
        Place::After(id) => (id, true),
        Place::Before(id) => (id, false),
    };
    let steps = work.steps_of(anchor)?;
    let mut seen = HashSet::new();
    for block in blocks {
        if !seen.insert(block.id()) {
            return Err(ApiError::invalid_op(
                reason::ID_TAKEN,
                "an id is used twice",
            ));
        }
        free(work, reserved, block.id())?;
    }
    if steps.len() == 1 && work.doc.body.blocks.len() + blocks.len() > MAX_BODY_BLOCKS {
        return Err(too_large("a document holds at most 50,000 blocks"));
    }
    if steps.len() > 1 {
        rec.touch(work, anchor);
    } else {
        rec.name(work, anchor);
    }
    let mut place = steps.clone();
    if after {
        *place.last_mut().expect("steps") += 1;
    }
    for block in blocks {
        match block {
            NewBlock::Para {
                id,
                text,
                style,
                look,
            } => {
                if let Some(style) = style {
                    check_style(&work.doc, style)?;
                }
                let blank = blank_paragraph(&work.doc);
                insert_pair(
                    work,
                    &place,
                    Block::paragraph(blank),
                    IdNode::Para(Arc::from(id.as_str())),
                )?;
                let path = Path::from(place.clone());
                if let Some(style) = style {
                    let at = Pos::new(path.clone(), 0);
                    edit::set_style(&mut work.doc, &at, &at, style);
                }
                if let Some(text) = text
                    && !text.is_empty()
                {
                    put_text(&mut work.doc, &path, 0, text);
                    if let Some(look) = look {
                        set_look(&mut work.doc, &path, 0, text.len(), look);
                    }
                }
            }
            NewBlock::Table { id, rows, cols } => {
                let table = make_table(&work.doc, *rows as usize, *cols as usize)?;
                let node = table_nodes(&mut work.ids, Arc::from(id.as_str()), &table);
                insert_pair(work, &place, Block::table(table), node)?;
            }
        }
        if place.len() == 1 {
            rec.created_top(&Arc::from(block.id()));
        }
        rec.names.insert(Arc::from(block.id()));
        *place.last_mut().expect("steps") += 1;
    }
    fix_container(work, rec, &steps);
    work.doc.renumber();
    Ok(())
}

fn insert_pair(work: &mut Work, steps: &[u32], block: Block, node: IdNode) -> ApiResult<()> {
    let mut slot = Some((block, node));
    with_container(
        &mut work.doc.body.blocks,
        &mut work.ids.body,
        steps,
        &mut |blocks, nodes, index| {
            if let Some((block, node)) = slot.take()
                && index <= blocks.len()
            {
                blocks.insert(index, block);
                nodes.insert(index, node);
            }
        },
    )
    .ok_or_else(|| ApiError::internal("a block has no place"))?;
    Ok(())
}

// --- remove ---

fn remove(work: &mut Work, rec: &mut Rec, blocks: &[String]) -> ApiResult<()> {
    let listed: HashSet<&str> = blocks.iter().map(String::as_str).collect();
    let mut found: Vec<(Vec<u32>, String)> = Vec::new();
    let mut seen = HashSet::new();
    for id in blocks {
        if !seen.insert(id.as_str()) {
            continue;
        }
        let Some(steps) = work.ids.find(id) else {
            continue;
        };
        // Inside another listed block: it goes with that one.
        let inside = (1..steps.len()).step_by(3).any(|n| {
            work.ids
                .node(&steps[..n])
                .is_some_and(|node| listed.contains(&**node.id()))
        });
        if !inside {
            found.push((steps, id.clone()));
        }
    }
    // Last first, so that the places of the ones before stay as they are.
    found.sort();
    found.reverse();
    let notes = !work.doc.footnotes.notes.is_empty() || !work.doc.endnotes.notes.is_empty();
    let before = notes.then(|| work.doc.clone());
    let styles = work.doc.styles.clone();
    let blank = Paragraph {
        props: styles.paragraph_look(None).0.clone(),
        base: styles.paragraph_look(None).1.clone(),
        mark: styles.paragraph_look(None).1.clone(),
        ..Paragraph::default()
    };
    for (steps, id) in &found {
        rec.touch(work, id);
        if let Some(node) = work.ids.node(steps) {
            node.each(&mut |i| {
                rec.removed.insert(i.clone());
                rec.names.insert(i.clone());
            });
        }
        let Ids { body, next } = &mut work.ids;
        let made = with_container(
            &mut work.doc.body.blocks,
            body,
            steps,
            &mut |blocks, nodes, index| {
                if index < blocks.len() {
                    blocks.remove(index);
                    nodes.remove(index);
                }
                // A container with nothing left gets an empty paragraph.
                if blocks.is_empty() {
                    let id: Id = Arc::from(format!("b{next}"));
                    *next += 1;
                    blocks.push(Block::paragraph(blank.clone()));
                    nodes.push(IdNode::Para(id.clone()));
                    Some(id)
                } else {
                    None
                }
            },
        )
        .flatten();
        if let Some(id) = made {
            if steps.len() == 1 {
                rec.created_top(&id);
            } else {
                rec.names.insert(id);
            }
        }
        fix_container(work, rec, steps);
    }
    if let Some(before) = before {
        edit::drop_notes_without_references(&before, &mut work.doc);
    }
    work.doc.renumber();
    Ok(())
}

// --- rows and columns ---

impl Work {
    fn table(&self, id: &str) -> ApiResult<(Vec<u32>, Path, Arc<Table>)> {
        let steps = self.steps_of(id)?;
        let path = Path::from(steps.clone());
        match self.doc.block(&path) {
            Some(Block::Table(t)) => Ok((steps, path, t.clone())),
            Some(Block::Paragraph(_)) => Err(wrong_block(id)),
            None => Err(ApiError::conflict(format!("the block {id} is not there"))),
        }
    }

    fn table_nodes_mut(&mut self, steps: &[u32]) -> Option<&mut Vec<Vec<Vec<IdNode>>>> {
        let (list, index) = super::ids::nodes_at(&mut self.ids.body, steps)?;
        match list.get_mut(index)? {
            IdNode::Table(_, rows) => Some(rows),
            IdNode::Para(_) => None,
        }
    }
}

/// Where each cell of a row starts (grid column) and how wide it is.
fn cell_spans(row: &aster_writer::Row) -> Vec<(usize, usize)> {
    let mut at = row.grid_before as usize;
    row.cells
        .iter()
        .map(|cell| {
            let span = (at, cell.span.max(1) as usize);
            at += span.1;
            span
        })
        .collect()
}

fn cell_covering(row: &aster_writer::Row, column: usize) -> Option<usize> {
    cell_spans(row)
        .iter()
        .position(|(start, span)| *start <= column && column < start + span)
}

fn rows(
    work: &mut Work,
    rec: &mut Rec,
    id: &str,
    at: u64,
    count: u64,
    action: TableDo,
) -> ApiResult<()> {
    let (steps, path, table) = work.table(id)?;
    let (at, count) = (at as usize, count as usize);
    let n = table.rows.len();
    let cell_of = |row: usize| Pos::new(path.cell_block(row, 0, 0), 0);
    match action {
        TableDo::Insert => {
            if at > n {
                return Err(out_of_range("rows go in at 0 to the number of rows"));
            }
            if n + count > 10_000 {
                return Err(out_of_range("a table holds at most 10,000 rows"));
            }
            rec.touch(work, id);
            for done in 0..count {
                let (row, above) = if at == 0 { (0, true) } else { (at - 1, false) };
                let pos = cell_of(row);
                edit::insert_rows(&mut work.doc, &pos, &pos, above);
                let now = work
                    .doc
                    .block(&path)
                    .and_then(Block::as_table)
                    .map_or(0, |t| t.rows.len());
                if now != n + done + 1 {
                    return Err(ApiError::invalid_op(
                        reason::STRUCTURE_BLOCKED,
                        "a row could not be put in here",
                    ));
                }
            }
            let Some(Block::Table(now)) = work.doc.block(&path).cloned() else {
                return Err(ApiError::internal("a table went"));
            };
            let made: Vec<Vec<Vec<IdNode>>> = (at..at + count)
                .map(|r| {
                    now.rows[r]
                        .cells
                        .iter()
                        .map(|cell| {
                            cell.blocks
                                .iter()
                                .map(|_| IdNode::Para(work.ids.make()))
                                .collect()
                        })
                        .collect()
                })
                .collect();
            let list = work
                .table_nodes_mut(&steps)
                .ok_or_else(|| ApiError::internal("a table has no ids"))?;
            for (i, row) in made.into_iter().enumerate() {
                list.insert(at + i, row);
            }
        }
        TableDo::Delete => {
            if at + count > n {
                return Err(out_of_range("rows reach past the table"));
            }
            if count >= n {
                return Err(ApiError::invalid_op(
                    reason::LAST_CELL,
                    "a table keeps at least one row",
                ));
            }
            rec.touch(work, id);
            edit::delete_rows(&mut work.doc, &cell_of(at), &cell_of(at + count - 1));
            let now = work
                .doc
                .block(&path)
                .and_then(Block::as_table)
                .map_or(0, |t| t.rows.len());
            if now != n - count {
                return Err(ApiError::invalid_op(
                    reason::STRUCTURE_BLOCKED,
                    "those rows could not be taken out",
                ));
            }
            let gone: Vec<IdNode> = {
                let list = work
                    .table_nodes_mut(&steps)
                    .ok_or_else(|| ApiError::internal("a table has no ids"))?;
                list.drain(at..at + count).flatten().flatten().collect()
            };
            for node in gone {
                node.each(&mut |i| {
                    rec.removed.insert(i.clone());
                });
            }
        }
    }
    work.doc.renumber();
    rec.tables.insert(Arc::from(id));
    Ok(())
}

fn columns(
    work: &mut Work,
    rec: &mut Rec,
    id: &str,
    at: u64,
    count: u64,
    action: TableDo,
) -> ApiResult<()> {
    let (steps, path, table) = work.table(id)?;
    let (at, count) = (at as usize, count as usize);
    let n = table.columns.len();
    let cell_pos = |row: usize, cell: usize| Pos::new(path.cell_block(row, cell, 0), 0);
    match action {
        TableDo::Insert => {
            if at > n {
                return Err(out_of_range("columns go in at 0 to the number of columns"));
            }
            if n + count > 63 {
                return Err(out_of_range("a table holds at most 63 columns"));
            }
            // A joined cell that the new column would go through.
            let cut = table
                .rows
                .iter()
                .any(|row| cell_spans(row).iter().any(|(s, w)| *s < at && at < s + w));
            if cut {
                return Err(ApiError::invalid_op(
                    reason::STRUCTURE_BLOCKED,
                    "a column cannot go through joined cells",
                ));
            }
            // Where each row's cells begin, to put the ids of new cells.
            let old_starts: Vec<usize> = table
                .rows
                .iter()
                .map(|row| cell_spans(row).iter().filter(|(s, _)| *s < at).count())
                .collect();
            let old_counts: Vec<usize> = table.rows.iter().map(|r| r.cells.len()).collect();
            rec.touch(work, id);
            for _ in 0..count {
                let (column, left) = if at == 0 { (0, true) } else { (at - 1, false) };
                let Some((row, cell)) = table
                    .rows
                    .iter()
                    .enumerate()
                    .find_map(|(r, row)| cell_covering(row, column).map(|c| (r, c)))
                else {
                    return Err(ApiError::invalid_op(
                        reason::STRUCTURE_BLOCKED,
                        "no cell to copy for the new column",
                    ));
                };
                let pos = cell_pos(row, cell);
                edit::insert_columns(&mut work.doc, &pos, &pos, left);
            }
            let Some(Block::Table(now)) = work.doc.block(&path).cloned() else {
                return Err(ApiError::internal("a table went"));
            };
            if now.columns.len() != n + count || now.rows.len() != table.rows.len() {
                return Err(ApiError::invalid_op(
                    reason::STRUCTURE_BLOCKED,
                    "the columns could not be put in",
                ));
            }
            for r in 0..now.rows.len() {
                let added = now.rows[r].cells.len().saturating_sub(old_counts[r]);
                let nodes: Vec<Vec<IdNode>> = (0..added)
                    .map(|_| vec![IdNode::Para(work.ids.make())])
                    .collect();
                let list = work
                    .table_nodes_mut(&steps)
                    .ok_or_else(|| ApiError::internal("a table has no ids"))?;
                for (i, cell) in nodes.into_iter().enumerate() {
                    list[r].insert(old_starts[r] + i, cell);
                }
            }
        }
        TableDo::Delete => {
            if at + count > n {
                return Err(out_of_range("columns reach past the table"));
            }
            if count >= n {
                return Err(ApiError::invalid_op(
                    reason::LAST_CELL,
                    "a table keeps at least one column",
                ));
            }
            let end = at + count;
            let cut = table.rows.iter().any(|row| {
                cell_spans(row).iter().any(|(s, w)| {
                    let overlaps = *s < end && at < s + w;
                    let inside = at <= *s && s + w <= end;
                    overlaps && !inside
                })
            });
            if cut {
                return Err(ApiError::invalid_op(
                    reason::STRUCTURE_BLOCKED,
                    "a column cannot be taken out of joined cells",
                ));
            }
            let Some((row, from, to)) = table.rows.iter().enumerate().find_map(|(r, row)| {
                Some((r, cell_covering(row, at)?, cell_covering(row, end - 1)?))
            }) else {
                return Err(ApiError::invalid_op(
                    reason::STRUCTURE_BLOCKED,
                    "no row has cells at those columns",
                ));
            };
            rec.touch(work, id);
            edit::delete_columns(&mut work.doc, &cell_pos(row, from), &cell_pos(row, to));
            let Some(Block::Table(now)) = work.doc.block(&path).cloned() else {
                return Err(ApiError::internal("a table went"));
            };
            if now.columns.len() != n - count {
                return Err(ApiError::invalid_op(
                    reason::STRUCTURE_BLOCKED,
                    "those columns could not be taken out",
                ));
            }
            // The cells that were inside, row by row; a row left with no
            // cell goes.
            let mut gone: Vec<IdNode> = Vec::new();
            let mut drop_rows = Vec::new();
            {
                let list = work
                    .table_nodes_mut(&steps)
                    .ok_or_else(|| ApiError::internal("a table has no ids"))?;
                for (r, row) in table.rows.iter().enumerate() {
                    let inside: Vec<usize> = cell_spans(row)
                        .iter()
                        .enumerate()
                        .filter(|(_, (s, w))| at <= *s && s + w <= end)
                        .map(|(i, _)| i)
                        .collect();
                    for i in inside.iter().rev() {
                        gone.extend(list[r].remove(*i));
                    }
                    if list[r].is_empty() {
                        drop_rows.push(r);
                    }
                }
                for r in drop_rows.iter().rev() {
                    list.remove(*r);
                }
            }
            for node in gone {
                node.each(&mut |i| {
                    rec.removed.insert(i.clone());
                });
            }
        }
    }
    work.doc.renumber();
    rec.tables.insert(Arc::from(id));
    Ok(())
}
