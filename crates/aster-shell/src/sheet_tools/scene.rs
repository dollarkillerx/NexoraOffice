//! What every workbook edit does around its change: refuse while someone
//! types, point the view at the sheet and cells (so the command that runs is
//! the one the person's own click would run), gather the steps it pushes
//! into one undo step, and say what happened.

use aster_sheets::{CellRange, CellRef, Change};
use serde_json::{Map, Value, json};

use super::args::{Span, Target};
use crate::office::{Refusal, SheetTab};

/// One tool call in progress on a tab.
pub(super) struct Scene {
    pub sheet: usize,
    depth: usize,
    version: u64,
    pub changes: Vec<Change>,
}

/// Start an edit: refused while a cell is being typed into or an input
/// method composes, and on a sheet that is not a worksheet.
pub(super) fn begin(tab: &mut SheetTab, sheet: usize) -> Result<Scene, String> {
    if tab.view.is_editing() || tab.view.is_composing() {
        return Err("the user is typing into a cell; try again in a moment".to_owned());
    }
    if tab
        .view
        .workbook()
        .sheets
        .get(sheet)
        .is_none_or(|s| s.kind != aster_sheets::SheetKind::Worksheet)
    {
        return Err("that sheet is a chart sheet or a dialog sheet; only worksheets can be edited".to_owned());
    }
    Ok(Scene {
        sheet,
        depth: tab.history.depth(),
        version: tab.history.version(),
        changes: Vec::new(),
    })
}

/// Start an edit that is not about cells of the sheet in front (a new
/// sheet): refused only while typing.
pub(super) fn begin_anywhere(tab: &mut SheetTab, sheet: usize) -> Result<Scene, String> {
    if tab.view.is_editing() || tab.view.is_composing() {
        return Err("the user is typing into a cell; try again in a moment".to_owned());
    }
    Ok(Scene {
        sheet,
        depth: tab.history.depth(),
        version: tab.history.version(),
        changes: Vec::new(),
    })
}

/// Show `sheet` and select `range`, as a click would.
pub(super) fn aim(tab: &mut SheetTab, sheet: usize, range: CellRange) {
    if sheet != tab.view.sheet_index() {
        tab.view.set_sheet(sheet);
    }
    tab.view.select_span(range);
}

/// Select the cells a range argument names, rows and columns whole.
pub(super) fn aim_at(tab: &mut SheetTab, sheet: usize, target: Target) {
    aim(tab, sheet, target.range);
}

/// Make the steps the call pushed one undo step and report. `extra` are
/// fields to put in the result.
pub(super) fn finish(
    tab: &mut SheetTab,
    scene: Scene,
    extra: Map<String, Value>,
) -> Result<(String, Vec<Change>), String> {
    tab.join_steps(scene.depth);
    let changed = tab.history.version() != scene.version;
    let name = tab
        .view
        .workbook()
        .sheets
        .get(tab.view.sheet_index())
        .map_or_else(String::new, |s| s.name.clone());
    let mut result = Map::new();
    result.insert("sheet".into(), json!(name));
    result.insert("changed".into(), json!(changed));
    if !changed {
        result.insert(
            "note".into(),
            json!("nothing changed: it was already so, or there was nothing to change"),
        );
    }
    result.extend(extra);
    Ok((Value::Object(result).to_string(), scene.changes))
}

/// The rows or columns of a target that must be cells (not whole lines).
pub(super) fn cells_only(target: Target, what: &str) -> Result<CellRange, String> {
    if target.span != Span::Cells {
        return Err(format!("{what} needs cells like B2:D9, not whole columns or rows"));
    }
    Ok(target.range)
}

/// What a refusal of a structure or data command says, for the caller.
pub(super) fn refusal_text(refusal: &Refusal) -> String {
    match refusal {
        Refusal::Holds(what) => format!(
            "the sheet holds {what}, which would not follow; change that part in the spreadsheet app"
        ),
        Refusal::Full => "inserting would push filled cells off the sheet".to_owned(),
        Refusal::LastSheet => "the only visible sheet cannot be deleted".to_owned(),
        Refusal::SheetHolds(what) => {
            format!("the sheet holds {what}, which deleting it would leave broken")
        }
        Refusal::Merged => "the rows to sort have merged cells".to_owned(),
        Refusal::NoData => "there is no data where the filter was to go".to_owned(),
        Refusal::Threaded => "a threaded comment changes only in Excel".to_owned(),
        Refusal::CellsMerged => "it would cut a merged area in two".to_owned(),
        Refusal::CellsFilter => {
            "it would cut the filter in two, or the filter hides rows".to_owned()
        }
        Refusal::NotOnList { message, .. } => {
            if message.is_empty() {
                "the entry is not on the cell's list".to_owned()
            } else {
                message.clone()
            }
        }
        Refusal::Data(text) => text.clone(),
        Refusal::Object(err) => format!("the picture or chart command was not carried out ({err:?})"),
    }
}

/// A cell range as `B2` or `B2:D9`.
pub(super) fn range_text(range: CellRange) -> String {
    range.to_string()
}

/// The cell at row/column, clamped to the sheet.
pub(super) fn at(row: u32, col: u32) -> CellRef {
    CellRef::new(
        row.min(aster_sheets::MAX_ROWS - 1),
        col.min(aster_sheets::MAX_COLUMNS - 1),
    )
}
