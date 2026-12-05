//! `edit_sheet`: rows, columns, cells, sheets, frozen panes, sorting and
//! copying a range. Each op runs the command the menus run.

use aster_sheets::paste::{PasteOptions, PasteWhat};
use aster_sheets::sort::{SortLevel, SortOptions};
use aster_sheets::{CellRange, CellRef, Change, MAX_COLUMNS, MAX_ROWS, NameProblem};
use serde_json::{Map, Value, json};

use super::args::{self, Span};
use super::scene::{self, Scene};
use crate::office::SheetTab;

const OPS: &[&str] = &[
    "insert_rows",
    "delete_rows",
    "insert_columns",
    "delete_columns",
    "insert_cells",
    "delete_cells",
    "hide_rows",
    "unhide_rows",
    "hide_columns",
    "unhide_columns",
    "freeze",
    "add_sheet",
    "rename_sheet",
    "delete_sheet",
    "move_sheet",
    "copy_sheet",
    "sort",
    "copy_range",
];

pub(super) fn run(
    tab: &mut SheetTab,
    a: &Value,
    language: &str,
) -> Result<(String, Vec<Change>), String> {
    let op = args::word(a, "op", OPS)?
        .ok_or_else(|| format!("`op` is needed: one of {}", OPS.join(", ")))?;
    let op = op.to_ascii_lowercase();
    let sheet = if op == "add_sheet" {
        match a["sheet"].as_str() {
            Some(_) => super::sheet_index(tab, a)?,
            None => tab.view.sheet_index(),
        }
    } else {
        super::sheet_index(tab, a)?
    };
    // Adding a sheet works from wherever the person is, even a chart sheet.
    let mut scene = if op == "add_sheet" {
        scene::begin_anywhere(tab, sheet)?
    } else {
        scene::begin(tab, sheet)?
    };
    let mut extra = Map::new();
    match op.as_str() {
        "insert_rows" | "delete_rows" | "insert_columns" | "delete_columns" => {
            let columns = op.ends_with("columns");
            let insert = op.starts_with("insert");
            let lines = lines(a, columns)?;
            scene::aim(tab, sheet, lines);
            tab.change_lines(columns, insert)
                .map_err(|r| scene::refusal_text(&r))?;
            extra.insert("range".into(), json!(lines.to_string()));
        }
        "insert_cells" | "delete_cells" => {
            let target = args::target(a, "range")?;
            let range = scene::cells_only(target, "`range`")?;
            let shift = args::word(a, "shift", &["down", "right", "up", "left"])?
                .ok_or("`shift` is needed: down or right to insert, up or left to delete")?
                .to_ascii_lowercase();
            let insert = op == "insert_cells";
            let right_left = shift == "right" || shift == "left";
            if insert != (shift == "down" || shift == "right") {
                return Err(if insert {
                    "inserting cells moves the others down or right".to_owned()
                } else {
                    "deleting cells moves the others up or left".to_owned()
                });
            }
            scene::aim(tab, sheet, range);
            tab.change_cells(right_left, insert)
                .map_err(|r| scene::refusal_text(&r))?;
            extra.insert("range".into(), json!(range.to_string()));
        }
        "hide_rows" | "unhide_rows" | "hide_columns" | "unhide_columns" => {
            let columns = op.ends_with("columns");
            let lines = lines(a, columns)?;
            scene::aim(tab, sheet, lines);
            tab.hide_lines(columns, op.starts_with("hide"));
            extra.insert("range".into(), json!(lines.to_string()));
        }
        "freeze" => {
            let rows = args::integer(a, "rows", 0, 1000)?.unwrap_or(0) as u32;
            let columns = args::integer(a, "columns", 0, 100)?.unwrap_or(0) as u32;
            tab.freeze(rows, columns);
            extra.insert("frozen_rows".into(), json!(rows));
            extra.insert("frozen_columns".into(), json!(columns));
        }
        "add_sheet" => {
            let base = crate::office::sheet_base(language);
            let index = tab
                .add_sheet(base)
                .ok_or("the workbook is being saved; try again in a moment")?;
            if let Some(name) = args::text(a, "new_name") {
                tab.rename_sheet(index, name)
                    .map_err(|p| name_problem(&p, name))?;
            }
            extra.insert("new_sheet".into(), json!(sheet_name(tab, index)));
        }
        "rename_sheet" => {
            let name = args::text(a, "new_name").ok_or("`new_name` is needed")?;
            tab.rename_sheet(sheet, name)
                .map_err(|p| name_problem(&p, name))?;
            extra.insert("new_name".into(), json!(name));
        }
        "delete_sheet" => {
            tab.delete_sheet(sheet)
                .map_err(|r| scene::refusal_text(&r))?;
        }
        "move_sheet" => {
            let count = tab.view.workbook().sheets.len() as i64;
            let position = args::integer(a, "position", 1, count)?
                .ok_or_else(|| format!("`position` is needed: from 1 to {count}"))?;
            tab.move_sheet(sheet, position as usize - 1);
            extra.insert("position".into(), json!(position));
        }
        "copy_sheet" => {
            let index = tab
                .copy_sheet(sheet, None)
                .ok_or("the sheet could not be copied (the workbook is being saved?)")?;
            if let Some(name) = args::text(a, "new_name") {
                tab.rename_sheet(index, name)
                    .map_err(|p| name_problem(&p, name))?;
            }
            extra.insert("new_sheet".into(), json!(sheet_name(tab, index)));
        }
        "sort" => sort(tab, &mut scene, a, &mut extra)?,
        "copy_range" => copy_range(tab, &mut scene, a, language, &mut extra)?,
        _ => unreachable!("the op was checked against the list"),
    }
    scene::finish(tab, scene, extra)
}

fn sheet_name(tab: &SheetTab, index: usize) -> String {
    tab.view
        .workbook()
        .sheets
        .get(index)
        .map_or_else(String::new, |s| s.name.clone())
}

fn name_problem(problem: &NameProblem, name: &str) -> String {
    match problem {
        NameProblem::Empty => "a sheet name cannot be empty".to_owned(),
        NameProblem::TooLong => format!("{name:?} is longer than 31 characters"),
        NameProblem::Character(c) => format!("a sheet name cannot have {c:?} in it"),
        NameProblem::Taken => format!("another sheet is already called {name:?}"),
        NameProblem::Reserved => format!("{name:?} is a name Excel keeps for itself"),
    }
}

/// The whole rows or columns a range argument stands for: lines as they
/// are, or the lines the cells touch.
fn lines(a: &Value, columns: bool) -> Result<CellRange, String> {
    let target = args::target(a, "range")?;
    let range = target.range;
    Ok(match (target.span, columns) {
        (Span::Rows, false) | (Span::Columns, true) => range,
        (Span::Cells, false) => CellRange::new(
            CellRef::new(range.first.row, 0),
            CellRef::new(range.last.row, MAX_COLUMNS - 1),
        ),
        (Span::Cells, true) => CellRange::new(
            CellRef::new(0, range.first.col),
            CellRef::new(MAX_ROWS - 1, range.last.col),
        ),
        (_, false) => return Err("this op takes rows like 5 or 5:6".to_owned()),
        (_, true) => return Err("this op takes columns like C or C:D".to_owned()),
    })
}

/// A sort key by the header's text in the first row, or by column letter.
fn key_column(tab: &SheetTab, range: CellRange, text: &str) -> Result<u32, String> {
    let wanted = text.trim();
    let sheet = tab.view.sheet();
    let workbook = tab.view.workbook();
    if let Some(sheet) = sheet {
        for col in range.first.col..=range.last.col {
            let header = sheet
                .cell(CellRef::new(range.first.row, col))
                .map(|cell| workbook.input_text(cell))
                .unwrap_or_default();
            if header.trim().eq_ignore_ascii_case(wanted) {
                return Ok(col);
            }
        }
    }
    let upper = wanted.to_ascii_uppercase();
    if let Some(col) = aster_sheets::address::column_index(&upper)
        && (range.first.col..=range.last.col).contains(&col)
    {
        return Ok(col);
    }
    Err(format!(
        "no column {wanted:?} in {range}: name a column letter or a header"
    ))
}

fn sort(
    tab: &mut SheetTab,
    scene: &mut Scene,
    a: &Value,
    extra: &mut Map<String, Value>,
) -> Result<(), String> {
    let target = args::target(a, "range")?;
    let range = scene::cells_only(target, "sort")?;
    scene::aim(tab, scene.sheet, range);
    let by_row = args::flag(a, "by_rows")?.unwrap_or(false);
    let header = match args::flag(a, "header")? {
        Some(h) => h,
        None => tab.sort_setup().header,
    };
    let keys = a["keys"].as_array().filter(|k| !k.is_empty());
    let mut levels = Vec::new();
    match keys {
        None => levels.push(SortLevel::new(
            if by_row {
                range.first.row
            } else {
                range.first.col
            },
            false,
        )),
        Some(keys) => {
            for key in keys {
                let column = key["column"].as_str().ok_or("each key needs a `column`")?;
                let order = args::word(key, "order", &["asc", "desc"])?
                    .unwrap_or("asc")
                    .eq_ignore_ascii_case("desc");
                let index = if by_row {
                    let row: u32 = column.trim().parse().map_err(|_| {
                        format!("with `by_rows`, a key's `column` is a row number, not {column:?}")
                    })?;
                    if row == 0 || !(range.first.row + 1..=range.last.row + 1).contains(&row) {
                        return Err(format!("row {row} is not in {range}"));
                    }
                    row - 1
                } else {
                    key_column(tab, range, column)?
                };
                levels.push(SortLevel::new(index, order));
            }
        }
    }
    let changes = tab
        .sort_by_levels(
            range,
            header,
            &levels,
            SortOptions {
                case_sensitive: false,
                by_row,
            },
        )
        .map_err(|r| scene::refusal_text(&r))?;
    scene.changes.extend(changes);
    extra.insert("range".into(), json!(range.to_string()));
    Ok(())
}

fn copy_range(
    tab: &mut SheetTab,
    scene: &mut Scene,
    a: &Value,
    language: &str,
    extra: &mut Map<String, Value>,
) -> Result<(), String> {
    let source = args::target(a, "range")?;
    let source = scene::cells_only(source, "`range`")?;
    let to = args::text(a, "to").ok_or("`to` is needed: the top left cell to copy to")?;
    let to = args::cell(to, "to")?;
    let what = match args::word(
        a,
        "paste",
        &[
            "all",
            "values",
            "formulas",
            "formats",
            "comments",
            "validation",
            "column_widths",
        ],
    )?
    .map(str::to_ascii_lowercase)
    .as_deref()
    {
        None | Some("all") => PasteWhat::All,
        Some("values") => PasteWhat::Values,
        Some("formulas") => PasteWhat::Formulas,
        Some("formats") => PasteWhat::Formats,
        Some("comments") => PasteWhat::Comments,
        Some("validation") => PasteWhat::Validation,
        _ => PasteWhat::ColumnWidths,
    };
    let options = PasteOptions {
        what,
        transpose: args::flag(a, "transpose")?.unwrap_or(false),
        ..PasteOptions::default()
    };
    let (rows, cols) = if options.transpose {
        (source.cols(), source.rows())
    } else {
        (source.rows(), source.cols())
    };
    if to.row + rows > MAX_ROWS || to.col + cols > MAX_COLUMNS {
        return Err("the copy would run off the sheet".to_owned());
    }
    let target = CellRange::single(to);
    let changes = tab
        .paste_range(scene.sheet, source, target, &options, language)
        .map_err(|r| match r {
            aster_sheets::paste::PasteRefusal::Merged => {
                "the copy would land on part of a merged area".to_owned()
            }
            aster_sheets::paste::PasteRefusal::Nothing => "there was nothing to copy".to_owned(),
        })?;
    scene.changes.extend(changes);
    extra.insert("from".into(), json!(source.to_string()));
    extra.insert("to".into(), json!(to.to_string()));
    Ok(())
}
