//! Accepting and rejecting tracked changes.
//!
//! - **Insertion**: accepted, the text stays and is no longer marked;
//!   rejected, the text goes.
//! - **Deletion**: accepted, the deleted text is gone for good; rejected, it
//!   comes back as ordinary text where it was, with the look it had.
//! - **Paragraph mark inserted**: accepted, the record goes; rejected, the
//!   paragraph is joined to the next one. **Paragraph mark deleted**: the
//!   other way round.
//! - **Formatting changes** (`w:pPrChange`, `w:rPrChange`): accepted, the
//!   record goes. Rejected, the formatting the file kept as it was comes
//!   back ([`crate::track::RunWas`], [`crate::track::ParaWas`]) for the
//!   paragraph, its mark and every run in it; a change whose old formatting
//!   is not known stays and is not counted.
//! - **Deletion inside an insertion** ([`crate::Deleted::inside`]): accepted,
//!   the text is gone; rejected on its own it is that insertion again;
//!   rejecting every change removes it.
//!
//! A move is a deletion and an insertion with the same author and date;
//! resolving one end alone leaves the other as it was.
//!
//! The functions take the whole document or the changes a range touches, and
//! return how many changes they resolved. A caret touches the change it is in
//! or at the edge of; a range touches every change it overlaps, a deletion
//! or paragraph mark it goes over, and a paragraph mark at its ends, but a
//! deletion at an end only when that is the start or the end of the
//! paragraph.

use std::collections::HashSet;
use std::sync::Arc;

use crate::track::{Annotation, story_ids};
use crate::{Block, Document, Paragraph, Path, Pos, Row, Run, RunLook, StoryId, paragraphs_of};

use super::{cell_layer_of, delete, merge_runs, rebase_look, style_base};

/// Accept every change in the document.
pub fn accept_all(doc: &mut Document) -> usize {
    resolve(doc, None, true)
}

/// Reject every change in the document.
pub fn reject_all(doc: &mut Document) -> usize {
    resolve(doc, None, false)
}

/// Accept the changes the range from `from` to `to` (in either order, in one
/// story) touches.
pub fn accept_in(doc: &mut Document, from: &Pos, to: &Pos) -> usize {
    match ordered(from, to) {
        Some(range) => resolve(doc, Some(range), true),
        None => 0,
    }
}

/// Reject the changes the range touches.
pub fn reject_in(doc: &mut Document, from: &Pos, to: &Pos) -> usize {
    match ordered(from, to) {
        Some(range) => resolve(doc, Some(range), false),
        None => 0,
    }
}

/// The two ends in order; nothing for ends in different stories.
fn ordered(from: &Pos, to: &Pos) -> Option<(Pos, Pos)> {
    if from.path.story != to.path.story {
        return None;
    }
    Some(if from <= to {
        (from.clone(), to.clone())
    } else {
        (to.clone(), from.clone())
    })
}

/// Does the stretch `a..b` of the paragraph at `path` (`len` long) lie in
/// the range? A caret touches what it is in or at the edge of. With a
/// selection, a stretch with width is touched when it shares at least one
/// character with the range: a change that merely begins where the range
/// ends, or ends where it begins, is not. A stretch with no width is
/// touched by a range that goes over it: a deletion strictly inside the
/// range, a paragraph mark the range contains (the mark is at the end of
/// the paragraph, so a range that ends there does not contain it). A
/// deletion at the very edge of the range counts only when the range covers
/// all of its paragraph (select all, or the paragraph); selecting "two "
/// does not accept the deletion after it, nor the insertion next to it.
fn touched(
    range: &Option<(Pos, Pos)>,
    path: &Path,
    a: usize,
    b: usize,
    len: usize,
    mark: bool,
) -> bool {
    let Some((f, t)) = range else {
        return true;
    };
    let start = Pos::new(path.clone(), a);
    let end = Pos::new(path.clone(), b);
    if f == t {
        start <= *f && *f <= end
    } else if a == b {
        if mark {
            *f <= start && start < *t
        } else {
            let whole = *f <= Pos::new(path.clone(), 0) && Pos::new(path.clone(), len) <= *t;
            (*f < start && start < *t)
                || (start == *f && a == 0 && whole)
                || (start == *t && a == len && whole)
        }
    } else {
        start < *t && end > *f
    }
}

/// There is something to resolve in the paragraph, found before changing it
/// so that a paragraph with nothing to do stays shared.
fn has_work(range: &Option<(Pos, Pos)>, path: &Path, p: &Paragraph, accept: bool) -> bool {
    let len = p.len();
    let marks = p.changes.inserted_mark.is_some() || p.changes.deleted_mark.is_some();
    if marks && touched(range, path, len, len, len, true) {
        return true;
    }
    let run_level = p.runs.iter().any(|run| run.was.is_some());
    if p.changes.formatting
        && (p.changes.was.is_some() || (!run_level && accept))
        && paragraph_formatting_touched(range, path, p)
    {
        return true;
    }
    let mut at = 0;
    for run in &p.runs {
        let stop = at + run.text.len();
        if run.was.is_some() && !run.text.is_empty() && touched(range, path, at, stop, len, false) {
            return true;
        }
        match &run.annotation {
            Some(Annotation::Inserted(_)) if touched(range, path, at, stop, len, false) => {
                return true;
            }
            Some(Annotation::Deleted(_)) if touched(range, path, at, at, len, false) => {
                return true;
            }
            _ => {}
        }
        at = stop;
    }
    false
}

fn resolve(doc: &mut Document, range: Option<(Pos, Pos)>, accept: bool) -> usize {
    // A table deleted as a whole is one change: a range in it takes it all.
    let range = super::track_whole::widen(doc, range);
    let stories = match &range {
        Some((from, _)) => vec![from.path.story],
        None => story_ids(doc),
    };
    let mut count = 0;
    let mut joins: Vec<Path> = Vec::new();
    let breaks = super::track_section::open_marks(doc);
    for story in stories {
        // Cells, tables and sections, then rows: removing one changes paths
        // in its table only, and the paragraphs to resolve are looked for
        // afterwards.
        count += super::track_whole::resolve(doc, story, &range, accept);
        count += super::track_table::resolve(doc, story, &range, accept);
        count += resolve_rows(doc, story, &range, accept);
        let work: Vec<Path> = doc
            .paragraphs_in(story)
            .into_iter()
            .filter(|(path, p)| has_work(&range, path, p, accept))
            .map(|(path, _)| path)
            .collect();
        for path in work {
            let (n, join) = resolve_at(doc, &range, &path, accept);
            count += n;
            if join {
                joins.push(path);
            }
        }
    }
    // Joins last and from the end, so that the paths stay good.
    let mut joined = false;
    for path in joins.into_iter().rev() {
        joined |= join_with_next(doc, &path);
    }
    super::track_section::settle(doc, &breaks, accept);
    // Rejected formatting can have taken a paragraph into or out of a list.
    if joined || (!accept && count > 0) {
        doc.renumber();
    }
    count
}

/// The paragraph's own formatting change (`w:pPrChange`, the mark's, or only
/// the fact that something was changed) is touched by the range: a caret or
/// selection anywhere in a paragraph that has no formatting change of its
/// runs; where it has, the range must cover the whole paragraph (what the
/// change list selects for the paragraph's own change), so that resolving a
/// change of one run does not resolve the paragraph's as well.
fn paragraph_formatting_touched(range: &Option<(Pos, Pos)>, path: &Path, p: &Paragraph) -> bool {
    let len = p.len();
    let Some((from, to)) = range else {
        return true;
    };
    if !p.runs.iter().any(|run| run.was.is_some()) || from == to && len == 0 {
        return touched(range, path, 0, len, len, false);
    }
    *from <= Pos::new(path.clone(), 0) && Pos::new(path.clone(), len) <= *to
}

/// Resolve the tracked formatting changes of the paragraph that the range
/// touches: each run's own (`w:rPrChange`), only the runs the range touches,
/// and the paragraph's (`w:pPrChange`). Accepting keeps the formatting as it
/// is; rejecting puts back what the file said it was (a change the file said
/// nothing about stays). How many changes that were, counted as
/// [`Document::changes`] lists them.
fn resolve_formatting(
    range: &Option<(Pos, Pos)>,
    path: &Path,
    p: &mut Paragraph,
    accept: bool,
    back: Option<RunLook>,
    len: usize,
) -> usize {
    let run_level = p.runs.iter().any(|run| run.was.is_some());
    if !p.changes.formatting && !run_level {
        return 0;
    }
    let mut count = 0;
    // The paragraph's own change: the file said what it was (rejecting puts
    // it back), or it is only known as a fact and no run has a record (only
    // accepting can resolve that).
    let own = p.changes.formatting
        && (p.changes.was.is_some() || (!run_level && accept))
        && paragraph_formatting_touched(range, path, p);
    if own {
        if !accept {
            if let Some(base) = back {
                for run in &mut p.runs {
                    rebase_look(&mut run.look, &p.base, &base);
                }
                rebase_look(&mut p.mark, &p.base, &base);
                p.base = base;
            }
            if let Some(was) = p.changes.was.as_deref() {
                if let Some(props) = &was.props {
                    p.props = props.clone();
                }
                if let Some(mark) = &was.mark {
                    p.mark = mark.clone();
                }
            }
        }
        p.changes.was = None;
        count += 1;
    }
    // The runs; neighbours with the same change are one change.
    let mut at = 0;
    let mut before: Option<Option<i64>> = None;
    for run in &mut p.runs {
        // A place (a field mark, a bookmark) has no text but can carry the
        // record of a formatting change like any other run.
        if run.text.is_empty() && run.was.is_none() {
            continue;
        }
        let end = at + run.text.len();
        let key = run
            .was
            .as_ref()
            .map(|was| was.change.as_ref().map(|c| c.id));
        if key.is_some() && touched(range, path, at, end, len, false) {
            if before != key {
                count += 1;
            }
            if let Some(was) = run.was.take()
                && !accept
            {
                run.look = was.look.clone();
                run.style = was.style.clone();
            }
        }
        before = key;
        at = end;
    }
    merge_runs(p);
    let remaining = p.runs.iter().any(|run| run.was.is_some());
    if own || (run_level && !remaining && p.changes.was.is_none()) {
        p.changes.formatting = remaining;
    }
    count
}

/// Resolve the paragraph at `path`.
pub(super) fn resolve_at(
    doc: &mut Document,
    range: &Option<(Pos, Pos)>,
    path: &Path,
    accept: bool,
) -> (usize, bool) {
    // The base look the paragraph goes back to when a rejected change had
    // another style.
    let back = if accept {
        None
    } else {
        doc.paragraph(path)
            .and_then(|p| {
                let was = p.changes.was.as_ref()?.props.as_ref()?;
                (was.style != p.props.style).then(|| was.style.clone())
            })
            .map(|style| {
                let layer = cell_layer_of(doc, path);
                style_base(&doc.styles, layer.as_deref(), style.as_deref()).1
            })
    };
    match doc.paragraph_mut(path) {
        Some(p) => resolve_paragraph(range, path, p, accept, back),
        None => (0, false),
    }
}

/// Every row of a table in the story that is tracked as inserted or deleted:
/// the table's path and the row's index, in reading order.
fn tracked_rows(blocks: &[Block], prefix: &mut Vec<u32>, out: &mut Vec<(Vec<u32>, usize)>) {
    for (i, block) in blocks.iter().enumerate() {
        prefix.push(i as u32);
        if let Block::Table(table) = block {
            for (r, row) in table.rows.iter().enumerate() {
                if row.inserted.is_some() || row.deleted.is_some() {
                    out.push((prefix.clone(), r));
                }
                for (c, cell) in row.cells.iter().enumerate() {
                    prefix.extend([r as u32, c as u32]);
                    tracked_rows(&cell.blocks, prefix, out);
                    prefix.truncate(prefix.len() - 2);
                }
            }
        }
        prefix.pop();
    }
}

/// Resolve the tracked rows the range touches. Accepted, an inserted row
/// stays and a deleted row goes; rejected, the other way round. A row that
/// stays has all of its paragraphs resolved the same way (its marks, its
/// deleted text); one that goes is removed with what is in it.
fn resolve_rows(
    doc: &mut Document,
    story: StoryId,
    range: &Option<(Pos, Pos)>,
    accept: bool,
) -> usize {
    let mut found = Vec::new();
    if let Some(blocks) = doc.story_blocks(story) {
        tracked_rows(blocks, &mut Vec::new(), &mut found);
    }
    let mut count = 0;
    // From the end: removing a row does not move what comes before it.
    for (steps, r) in found.into_iter().rev() {
        let table = Path { story, steps };
        let Some(t) = doc.block(&table).and_then(Block::as_table) else {
            continue;
        };
        let Some(row) = t.rows.get(r) else { continue };
        let paths = row_paragraphs(&table, row, r);
        if let Some((from, to)) = range {
            let (Some(first), Some(last)) = (paths.first(), paths.last()) else {
                continue;
            };
            let end = doc.paragraph(last).map_or(0, Paragraph::len);
            let (a, b) = (Pos::new(first.clone(), 0), Pos::new(last.clone(), end));
            if !(*from <= b && a <= *to) {
                continue;
            }
        }
        // Inserted by one and deleted by another: it goes either way.
        let removed = match (row.inserted.is_some(), row.deleted.is_some()) {
            (true, true) => true,
            (_, true) => accept,
            _ => !accept,
        };
        if removed {
            let at = Pos::new(table.cell_block(r, 0, 0), 0);
            if doc.paragraph(&at.path).is_some() {
                super::delete_rows(doc, &at, &at);
                count += 1;
            }
            continue;
        }
        for path in paths.iter().rev() {
            let (_, join) = resolve_at(doc, &None, path, accept);
            if join {
                join_with_next(doc, path);
            }
        }
        if let Some(Block::Table(t)) = doc.block_mut(&table) {
            let row = &mut Arc::make_mut(t).rows[r];
            row.inserted = None;
            row.deleted = None;
        }
        count += 1;
    }
    count
}

/// The path of every paragraph in the cells of a row.
fn row_paragraphs(table: &Path, row: &Row, r: usize) -> Vec<Path> {
    let mut out = Vec::new();
    for (c, cell) in row.cells.iter().enumerate() {
        for (inner, _) in paragraphs_of(&cell.blocks) {
            let mut steps = table.steps.clone();
            steps.extend([r as u32, c as u32]);
            steps.extend(inner.steps);
            out.push(table.with_steps(steps));
        }
    }
    out
}

/// Resolve what is in one paragraph. How many changes it was, and whether
/// the paragraph's mark goes (it is to be joined to the next paragraph).
fn resolve_paragraph(
    range: &Option<(Pos, Pos)>,
    path: &Path,
    p: &mut Paragraph,
    accept: bool,
    back: Option<RunLook>,
) -> (usize, bool) {
    let len = p.len();
    let formatting = resolve_formatting(range, path, p, accept, back, len);
    let mut seen: HashSet<(bool, i64)> = HashSet::new();
    let mut runs: Vec<Run> = Vec::with_capacity(p.runs.len());
    // The insertions this resolves: a deletion inside one that goes does not
    // come back as it.
    let mut going: HashSet<i64> = HashSet::new();
    let mut from = 0;
    for run in &p.runs {
        let to = from + run.text.len();
        if let Some(Annotation::Inserted(change)) = &run.annotation
            && touched(range, path, from, to, len, false)
        {
            going.insert(change.id);
        }
        from = to;
    }
    let mut at = 0;
    for run in std::mem::take(&mut p.runs) {
        let end = at + run.text.len();
        match run.annotation.clone() {
            Some(Annotation::Inserted(change)) if touched(range, path, at, end, len, false) => {
                seen.insert((true, change.id));
                if accept {
                    let mut run = run;
                    run.annotation = None;
                    runs.push(run);
                }
            }
            Some(Annotation::Deleted(deleted)) if touched(range, path, at, at, len, false) => {
                seen.insert((false, deleted.change.id));
                // Rejecting every change takes out text that was somebody's
                // insertion too; rejecting this one brings that back.
                let brought_back = deleted
                    .inside
                    .as_ref()
                    .is_none_or(|inside| range.is_some() && !going.contains(&inside.id));
                if !accept && brought_back {
                    for mut shown in deleted.shown(&p.base) {
                        shown.annotation = deleted.inside.clone().map(Annotation::Inserted);
                        // A drawing keeps where it was read from: its bytes
                        // are what is written for a shape or a chart.
                        if !matches!(shown.kind, crate::Inline::Drawing(_)) {
                            shown.source = None;
                        }
                        runs.push(shown);
                    }
                }
            }
            _ => runs.push(run),
        }
        at = end;
    }
    p.runs = runs;
    merge_runs(p);
    let mut count = seen.len() + formatting;
    let mut join = false;
    if touched(range, path, at, at, len, true) {
        if p.changes.inserted_mark.take().is_some() {
            count += 1;
            join |= !accept;
        }
        if p.changes.deleted_mark.take().is_some() {
            count += 1;
            join |= accept;
        }
    }
    (count, join)
}

/// The paragraph's mark goes: it and the paragraph after it in the same
/// container become one. Not possible for the last paragraph of a container;
/// its mark is only forgotten.
pub(super) fn join_with_next(doc: &mut Document, path: &Path) -> bool {
    let Some(&last) = path.steps.last() else {
        return false;
    };
    let mut next = path.steps.clone();
    *next.last_mut().expect("a path has steps") = last + 1;
    let next = path.with_steps(next);
    let Some(p) = doc.paragraph(path) else {
        return false;
    };
    if doc.paragraph(&next).is_none() {
        return false;
    }
    let at = Pos::new(path.clone(), p.len());
    delete(doc, &at, &Pos::new(next, 0));
    true
}
