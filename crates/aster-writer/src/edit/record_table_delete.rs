//! Deleting a whole table while tracking.
//!
//! As Word does it: every row is marked deleted and the text in its cells
//! becomes deleted text (what [`super::record::delete_rows`] does for rows),
//! so that the table is listed as one change
//! ([`crate::track_table::whole_deleted`]); accepting takes it away,
//! rejecting brings it back. Rows the reviewer inserted themselves go for
//! good, as for rows.
//!
//! A table that holds something a deletion cannot keep is not deleted while
//! tracking (the command is refused rather than leave the deletion
//! untracked): a note reference, a page-number field, a ruby text, a page or
//! column break. Text, tabs, line breaks, pictures, shapes, charts and text
//! boxes are kept in the deletion.

use crate::track::{Annotation, Reviewer};
use crate::{Block, Document, Inline, Path, Pos, paragraphs_of};

use super::record::keepable;
use super::table::cell_at;

/// Every paragraph of the table at `table`, nested tables included, can be
/// shown and brought back in a deletion.
fn keepable_table(doc: &Document, table: &Path, who: &Reviewer) -> bool {
    let Some(Block::Table(t)) = doc.block(table) else {
        return false;
    };
    t.rows.iter().all(|row| {
        row.cells.iter().all(|cell| {
            paragraphs_of(&cell.blocks).iter().all(|(_, p)| {
                p.runs.iter().all(|run| {
                    let own = matches!(&run.annotation,
                        Some(Annotation::Inserted(c)) if c.author == who.author);
                    run.text.is_empty()
                        || keepable(run)
                        || own
                        || matches!(run.kind, Inline::Marker)
                })
            })
        })
    })
}

/// Whether the table the caret at `at` is in can be deleted: it is in a
/// table and, with `who` (tracking on), nothing in the table is beyond a
/// tracked deletion.
pub fn can_delete_table(doc: &Document, who: Option<&Reviewer>, at: &Pos) -> bool {
    let Some(cell) = cell_at(doc, at) else {
        return false;
    };
    match who {
        Some(who) => keepable_table(doc, &cell.table, who),
        None => true,
    }
}

/// Take out the table `at` is in, as [`super::delete_table`] does; with
/// `who` it is a tracked deletion of every row. The caret goes to where the
/// table was: its first cell while the table stays as a deletion.
pub fn delete_table(doc: &mut Document, who: Option<&Reviewer>, at: &Pos) -> Pos {
    let Some(who) = who else {
        return super::delete_table(doc, at);
    };
    if !can_delete_table(doc, Some(who), at) {
        return at.clone();
    }
    let Some(cell) = cell_at(doc, at) else {
        return at.clone();
    };
    let table = cell.table;
    let (first, last) = match doc.block(&table) {
        Some(Block::Table(t)) if !t.rows.is_empty() => (
            crate::track_table::row_first_pos(&table, 0, &t.rows[0]),
            crate::track_table::row_first_pos(&table, t.rows.len() - 1, &t.rows[t.rows.len() - 1]),
        ),
        _ => return at.clone(),
    };
    let (Some(first), Some(last)) = (first, last) else {
        return at.clone();
    };
    super::record::delete_rows(doc, Some(who), &first, &last);
    // Rows made by the reviewer are gone; when all were, so is the table.
    match doc.block(&table) {
        Some(Block::Table(t)) if !t.rows.is_empty() => {
            crate::track_table::row_first_pos(&table, 0, &t.rows[0]).unwrap_or(first)
        }
        _ => super::nearest_pos(doc, &first),
    }
}
