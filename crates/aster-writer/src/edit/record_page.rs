//! Whole tables and section breaks while tracking.
//!
//! - **A table made here** ([`insert_table`]) is a tracked insertion: every
//!   row is inserted (`w:ins` in `w:trPr`) and so is every paragraph mark in
//!   it, all by one change. When the paragraph the table was put into was cut
//!   (the caret was not at its start) the mark of its first half is part of
//!   the same change. Rows that are all insertions by one author at one date
//!   are one change to the user ([`crate::track_table::whole_inserted`]):
//!   one entry in the list, one stop, and accepting or rejecting it takes the
//!   whole table. Rejecting removes the table and joins the two halves of
//!   the paragraph again.
//! - **A section break made here** ([`insert_section_break`]) is a tracked
//!   insertion of a paragraph mark that carries the section properties: the
//!   mark that ends the first half is inserted. Where the new break changed
//!   how the section after it starts, the section after it carries a record
//!   of its old properties by the same change. Rejecting joins the two
//!   paragraphs and the section after the break wins, as when a break is
//!   deleted by hand; the old properties come back with it.
//! - **A section break taken out** ([`remove_section_break`]) is a deleted
//!   paragraph mark: the paragraph that carries the break keeps it and its
//!   mark is marked deleted. Accepting joins it to the next paragraph, whose
//!   section is the one that stays. (Untracked, the command takes the break
//!   out and leaves the paragraphs apart: accepting the tracked edit is not
//!   the same document then, it also joins the text.)

use std::sync::Arc;

use crate::track::Reviewer;
use crate::{Block, Document, Path, Pos, Section, SectionWas, Twips};

use super::page::{SectionBreak, section_at};
use super::record::Tracker;
use super::story::section_mut;
use super::{Selection, locate};

/// Put a new table of `rows` by `columns` at `at` as [`super::insert_table`]
/// does; with `who` it is a tracked insertion (see the module documentation).
pub fn insert_table(
    doc: &mut Document,
    who: Option<&Reviewer>,
    at: &Pos,
    rows: usize,
    columns: usize,
    width: Twips,
) -> Pos {
    let Some(who) = who else {
        return super::insert_table(doc, at, rows, columns, width);
    };
    let Some(start) = locate(doc, at) else {
        return at.clone();
    };
    // The paragraph is cut when the caret is not at its start.
    let cut = start.offset > 0 && doc.paragraph(&start.path).is_some();
    let caret = super::insert_table(doc, &start, rows, columns, width);
    if caret == start || caret.path.steps.len() < 4 {
        return caret;
    }
    let table = caret
        .path
        .with_steps(caret.path.steps[..caret.path.steps.len() - 3].to_vec());
    let change = Tracker::new(doc, who).change();
    if let Some(Block::Table(t)) = doc.block_mut(&table) {
        let t = Arc::make_mut(t);
        for row in &mut t.rows {
            row.inserted = Some(change.clone());
            for cell in &mut row.cells {
                for block in &mut cell.blocks {
                    if let Block::Paragraph(p) = block {
                        Arc::make_mut(p).changes.inserted_mark = Some(change.clone());
                    }
                }
            }
        }
    }
    if cut && let Some(p) = doc.paragraph_mut(&start.path) {
        p.changes.inserted_mark = Some(change);
    }
    caret
}

/// Whether [`insert_section_break`] can put a break at `at`.
pub fn can_insert_section_break(doc: &Document, at: &Pos) -> bool {
    at.path.story.is_body()
        && at.path.steps.len() == 1
        && doc.paragraph(&at.path).is_some()
        && section_at(doc, &at.path).is_some()
}

/// A section break at `at` as [`super::insert_section_break`] does; with
/// `who` it is a tracked insertion (see the module documentation).
pub fn insert_section_break(
    doc: &mut Document,
    who: Option<&Reviewer>,
    at: &Pos,
    start: SectionBreak,
) -> Option<Selection> {
    let Some(who) = who else {
        return super::insert_section_break(doc, at, start);
    };
    if !can_insert_section_break(doc, at) {
        return None;
    }
    let index = section_at(doc, &at.path)?;
    let old: Arc<Section> = doc.sections().get(index)?.1.clone();
    let selection = super::insert_section_break(doc, at, start)?;
    let change = Tracker::new(doc, who).change();
    // What the break did to the section after it.
    if let Some(after) = section_mut(doc, index + 1)
        && (after.start != old.start || after.page_number_start != old.page_number_start)
    {
        let was = Section {
            start: old.start,
            page_number_start: old.page_number_start,
            ..after.clone()
        };
        after.was = Some(Arc::new(SectionWas::of(&was, change.clone())));
    }
    if let Some(p) = doc.paragraph_mut(&at.path) {
        p.changes.inserted_mark = Some(change);
    }
    Some(selection)
}

/// Take out the section break of the paragraph at `path` (see
/// [`super::remove_section_break`]); with `who` its mark is marked deleted
/// and the break stays until the change is accepted. False where there is no
/// break, or where the break is deleted already.
pub fn remove_section_break(doc: &mut Document, who: Option<&Reviewer>, path: &Path) -> bool {
    let Some(who) = who else {
        return super::remove_section_break(doc, path);
    };
    let Some(carrier) = super::section_break_for(doc, path) else {
        return false;
    };
    let change = Tracker::new(doc, who).change();
    match doc.paragraph_mut(&carrier) {
        Some(p) if p.changes.deleted_mark.is_none() => {
            // A mark inserted here is really taken out.
            if p.changes
                .inserted_mark
                .as_ref()
                .is_some_and(|c| c.author == who.author)
            {
                return super::remove_section_break(doc, &carrier);
            }
            p.changes.deleted_mark = Some(change);
            true
        }
        _ => false,
    }
}
