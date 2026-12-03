//! The style of a table and its look switches.
//!
//! A table made from a file has a table style (`w:tblStyle`, or the file's
//! default one) and six switches (`w:tblLook`: header row, total row, first
//! column, last column, banded rows, banded columns) that say which of its
//! conditional parts apply. What the style gives the table's cells is final
//! in the model (see [`crate::table_style`]); giving the table another style
//! or other switches makes the cells that had what the old ones gave them
//! take what the new ones give, and the paragraphs in them follow (a header
//! row in bold, a colour for the text). A cell that was changed by hand
//! (other borders or shading than the style gave) keeps them.
//!
//! Everything acts on the innermost table the position is in. A document
//! made here has no table styles: nothing is offered, and a style is
//! refused with [`TableStyleError::UnknownStyle`].

use std::sync::Arc;

use super::*;
use crate::table_style::{TableLook, TableStyleInfo, refit_table};

/// Why a table style command was refused (nothing changed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableStyleError {
    /// The position is not in a table.
    NotInTable,
    /// The name is not a table style of the document (or the document has
    /// none).
    UnknownStyle,
}

/// The style and the switches of a table, and the styles to offer.
#[derive(Clone, Debug, PartialEq)]
pub struct TableStyleState {
    /// The table's own style; `None` where it has none (it has the
    /// document's default table style then, [`TableStyleState::effective`]).
    pub style: Option<Arc<str>>,
    /// The style that is in effect: the table's or the default one.
    pub effective: Option<Arc<str>>,
    pub look: TableLook,
    /// The styles to offer, best first.
    pub offered: Vec<TableStyleInfo>,
}

/// Which switches to change; `None` leaves a switch as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LookPatch {
    pub first_row: Option<bool>,
    pub last_row: Option<bool>,
    pub first_col: Option<bool>,
    pub last_col: Option<bool>,
    /// Banded rows: `Some(true)` shows them.
    pub banded_rows: Option<bool>,
    /// Banded columns: `Some(true)` shows them.
    pub banded_cols: Option<bool>,
}

/// The table styles of the document to offer, best first; empty where the
/// document has none (one made here).
pub fn table_styles(doc: &Document) -> Vec<TableStyleInfo> {
    if doc.table_styles.get().is_none() {
        return Vec::new();
    }
    doc.styles
        .table_styles()
        .into_iter()
        .map(|s| TableStyleInfo {
            id: s.id.clone(),
            name: s.name.clone(),
        })
        .collect()
}

/// The style and the switches of the table `pos` is in, `None` outside
/// tables.
pub fn table_style_of(doc: &Document, pos: &Pos) -> Option<TableStyleState> {
    let cell = cell_at(doc, pos)?;
    let table = table_of(doc, &cell.table)?;
    let set = doc.table_styles.get();
    Some(TableStyleState {
        style: table.props.style.clone(),
        effective: table
            .props
            .style
            .clone()
            .filter(|id| is_table_style(&doc.styles, id))
            .or_else(|| set.and_then(|s| s.default_style())),
        look: table.props.look,
        offered: table_styles(doc),
    })
}

/// Give the table `pos` is in the table style `style` (`None` for the
/// document's default one). `Ok(false)` where it has it already. Errors:
/// `NotInTable`, `UnknownStyle` (no such table style).
pub fn set_table_style(
    doc: &mut Document,
    pos: &Pos,
    style: Option<&str>,
) -> Result<bool, TableStyleError> {
    let cell = cell_at(doc, pos).ok_or(TableStyleError::NotInTable)?;
    if doc.table_styles.0.is_none() {
        return Err(TableStyleError::UnknownStyle);
    }
    let wanted: Option<Arc<str>> = match style {
        Some(id) => {
            let found = doc
                .styles
                .get(id)
                .filter(|s| s.kind == StyleKind::Table)
                .ok_or(TableStyleError::UnknownStyle)?;
            Some(found.id.clone())
        }
        None => None,
    };
    let look = table_of(doc, &cell.table)
        .ok_or(TableStyleError::NotInTable)?
        .props
        .look;
    Ok(refit(doc, &cell.table, wanted, look))
}

/// Set the look switches of the table `pos` is in. `Ok(false)` where they
/// are as asked. Errors: `NotInTable`, `UnknownStyle` (the document has no
/// table styles, so the switches mean nothing).
pub fn set_table_look(
    doc: &mut Document,
    pos: &Pos,
    patch: &LookPatch,
) -> Result<bool, TableStyleError> {
    let cell = cell_at(doc, pos).ok_or(TableStyleError::NotInTable)?;
    if doc.table_styles.0.is_none() {
        return Err(TableStyleError::UnknownStyle);
    }
    let table = table_of(doc, &cell.table).ok_or(TableStyleError::NotInTable)?;
    let mut look = table.props.look;
    let style = table.props.style.clone();
    if let Some(v) = patch.first_row {
        look.first_row = v;
    }
    if let Some(v) = patch.last_row {
        look.last_row = v;
    }
    if let Some(v) = patch.first_col {
        look.first_col = v;
    }
    if let Some(v) = patch.last_col {
        look.last_col = v;
    }
    if let Some(v) = patch.banded_rows {
        look.no_h_band = !v;
    }
    if let Some(v) = patch.banded_cols {
        look.no_v_band = !v;
    }
    Ok(refit(doc, &cell.table, style, look))
}

fn is_table_style(sheet: &crate::StyleSheet, id: &str) -> bool {
    sheet.get(id).is_some_and(|s| s.kind == StyleKind::Table)
}

/// Refit the table at `path` to `style` and `look` and let the paragraphs of
/// the cells follow. Whether anything changed.
fn refit(doc: &mut Document, path: &Path, style: Option<Arc<str>>, look: TableLook) -> bool {
    let Some(set) = doc.table_styles.0.clone() else {
        return false;
    };
    let styles = doc.styles.clone();
    let Some(table) = table_mut(doc, path) else {
        return false;
    };
    let done = refit_table(&*set, table, style, look);
    for (r, c, was, now) in &done.layers {
        let inside: Vec<Path> = doc
            .paragraphs_in(path.story)
            .into_iter()
            .map(|(p, _)| p)
            .filter(|p| {
                p.in_cell()
                    .is_some_and(|(t, row, cell, _)| &t == path && row == *r && cell == *c)
            })
            .collect();
        for p in inside {
            if let Some(para) = doc.paragraph_mut(&p) {
                crate::edit::style::refit_layer(para, &styles, was.as_deref(), now.as_deref());
            }
        }
    }
    if done.changed {
        doc.renumber();
    }
    done.changed
}

/// The paths of the tables of `doc` and of the tables inside their cells.
fn table_paths(doc: &Document) -> Vec<Path> {
    fn walk(blocks: &[Block], here: &dyn Fn(usize) -> Path, out: &mut Vec<Path>) {
        for (i, block) in blocks.iter().enumerate() {
            let Block::Table(table) = block else {
                continue;
            };
            let path = here(i);
            out.push(path.clone());
            for (r, row) in table.rows.iter().enumerate() {
                for (c, cell) in row.cells.iter().enumerate() {
                    walk(&cell.blocks, &|b| path.cell_block(r, c, b), out);
                }
            }
        }
    }
    let mut out = Vec::new();
    for story in doc.all_stories() {
        if let Some(blocks) = doc.story_blocks(story) {
            walk(blocks, &|i| Path::in_story(story, i), &mut out);
        }
    }
    out
}

/// What the saver needs: the tables of `original` that `edited` gave another
/// style or other switches are given them too (their cells follow, the
/// paragraphs in the cells with them), so that what is left to differ is
/// what was changed by hand. Returns the paths of those tables.
pub fn follow_table_styles(original: &mut Document, edited: &Document) -> Vec<Path> {
    if edited.table_styles.0.is_none() {
        return Vec::new();
    }
    let mut done = Vec::new();
    for path in table_paths(original) {
        let (Some(was), Some(now)) = (table_of(original, &path), table_of(edited, &path)) else {
            continue;
        };
        let same_shape = was.rows.len() == now.rows.len()
            && was
                .rows
                .iter()
                .zip(&now.rows)
                .all(|(a, b)| a.cells.len() == b.cells.len());
        if !same_shape || (was.props.style == now.props.style && was.props.look == now.props.look) {
            continue;
        }
        let (style, look) = (now.props.style.clone(), now.props.look);
        if refit(original, &path, style, look) {
            done.push(path);
        }
    }
    done
}
