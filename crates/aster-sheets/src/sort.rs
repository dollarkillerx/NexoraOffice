//! Sorting rows, as Excel's "Sort A to Z" and "Sort Z to A" do.
//!
//! The rows of a range are put in the order of one column's values:
//! numbers (dates are numbers), then text (letter case does not count),
//! then TRUE and FALSE, then errors; empty cells go last whichever way the
//! sort goes. Rows that compare equal keep their order. A formula moves
//! with its row, its relative references with it, as a paste would move
//! them. One cell selected sorts the block of data around it, without its
//! header row if it seems to have one. Rows an autofilter hides are left
//! where they are. Notes and links on one cell move with their row (or
//! column); a link that covers several cells stays where it is.
//!
//! A sort may have several levels (the first column decides, the next ones
//! break ties), put text in the order of a list (weekdays, months), tell
//! letter case apart, and sort the columns of the range left to right by
//! the values of rows instead.

use std::cmp::Ordering;
use std::sync::Arc;

use crate::address::{CellRange, CellRef, MAX_COLUMNS, MAX_ROWS};
use crate::model::{Cell, Sheet, Value, Workbook};

/// Why rows cannot be sorted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SortRefusal {
    /// Merged cells in the range: their rows cannot be told apart.
    Merged,
    /// A threaded comment in the range: it cannot move with its row.
    Threaded,
    /// Nothing to sort.
    Empty,
}

/// What a sort did.
#[derive(Clone, Debug, PartialEq)]
pub struct Sorted {
    /// The rows sorted, without a header.
    pub range: CellRange,
    /// The cells to put.
    pub cells: Vec<(CellRef, Option<Cell>)>,
    /// The notes of the range as they are after the sort: they move with
    /// their rows. Empty when the range has none.
    pub comments: Vec<(CellRef, Option<crate::comment::Comment>)>,
    /// The sheet's links after the sort, when they change: a link on one
    /// cell moves with its row. A link that covers several cells stays
    /// where it is (Excel moves cells, and such a link belongs to an area).
    pub links: Option<Vec<crate::link::Hyperlink>>,
}

impl Sheet {
    /// The block of data around a cell: grown row by row and column by
    /// column while a row or column next to it has something in it, as
    /// Excel's "current region".
    pub fn current_region(&self, at: CellRef) -> CellRange {
        let mut range = CellRange::single(at);
        let filled = |range: CellRange| self.cells_in(range).any(|(_, c)| !c.is_blank());
        loop {
            let mut grown = range;
            if range.first.row > 0 {
                let above = CellRange::new(
                    CellRef::new(range.first.row - 1, range.first.col),
                    CellRef::new(range.first.row - 1, range.last.col),
                );
                if filled(above) {
                    grown.first.row -= 1;
                }
            }
            if range.last.row + 1 < MAX_ROWS {
                let below = CellRange::new(
                    CellRef::new(range.last.row + 1, range.first.col),
                    CellRef::new(range.last.row + 1, range.last.col),
                );
                if filled(below) {
                    grown.last.row += 1;
                }
            }
            if range.first.col > 0 {
                let left = CellRange::new(
                    CellRef::new(grown.first.row, range.first.col - 1),
                    CellRef::new(grown.last.row, range.first.col - 1),
                );
                if filled(left) {
                    grown.first.col -= 1;
                }
            }
            if range.last.col + 1 < MAX_COLUMNS {
                let right = CellRange::new(
                    CellRef::new(grown.first.row, range.last.col + 1),
                    CellRef::new(grown.last.row, range.last.col + 1),
                );
                if filled(right) {
                    grown.last.col += 1;
                }
            }
            if grown == range {
                return range;
            }
            range = grown;
        }
    }

    /// Whether the first row of a block looks like a header, as Excel
    /// guesses it: every cell of that row that is not blank is plain text,
    /// and in some column the row under it holds something that is not
    /// text (a number, a date, a truth value).
    pub fn has_header(&self, range: CellRange) -> bool {
        if range.rows() < 2 {
            return false;
        }
        let first = range.first.row;
        let mut texts = 0;
        for col in range.first.col..=range.last.col {
            let Some(cell) = self
                .cell(CellRef::new(first, col))
                .filter(|c| !c.is_blank())
            else {
                continue;
            };
            if !matches!(cell.value, Value::Text(_)) || cell.formula.is_some() {
                return false;
            }
            texts += 1;
        }
        texts > 0
            && (range.first.col..=range.last.col).any(|col| {
                self.cell(CellRef::new(first + 1, col))
                    .is_some_and(|c| !c.is_blank() && !matches!(c.value, Value::Text(_)))
            })
    }
}

/// One level of a sort: the column (or, sorting left to right, the row)
/// whose values give the order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SortLevel {
    /// The column index, or the row index when sorting by row.
    pub key: u32,
    pub descending: bool,
    /// Text goes in the order of this list (days of the week, months),
    /// then what is not on it, in the usual order. Compared without regard
    /// to letter case.
    pub custom: Option<Vec<String>>,
}

impl SortLevel {
    pub fn new(key: u32, descending: bool) -> Self {
        Self {
            key,
            descending,
            custom: None,
        }
    }
}

/// How a sort treats what it compares.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SortOptions {
    /// "a" comes before "A" rather than being equal to it.
    pub case_sensitive: bool,
    /// Sort the columns of the range left to right by the values of rows.
    pub by_row: bool,
}

impl Workbook {
    /// Sort the rows of `range` on `sheet` by column `key`. Returns the
    /// cells to put; the sheet is not changed here.
    pub fn sort_rows(
        &self,
        sheet: usize,
        range: CellRange,
        key: u32,
        descending: bool,
    ) -> Result<Sorted, SortRefusal> {
        self.sort_by(
            sheet,
            range,
            &[SortLevel::new(key, descending)],
            SortOptions::default(),
        )
    }

    /// Sort the rows of `range` (or, with `by_row`, its columns) by several
    /// levels: the first decides, the next ones break ties. Rows that
    /// compare equal keep their order. Rows an autofilter hides stay where
    /// they are. The sheet is not changed here.
    pub fn sort_by(
        &self,
        sheet: usize,
        range: CellRange,
        levels: &[SortLevel],
        options: SortOptions,
    ) -> Result<Sorted, SortRefusal> {
        let Some(sheet) = self.sheets.get(sheet) else {
            return Err(SortRefusal::Empty);
        };
        if levels.is_empty() {
            return Err(SortRefusal::Empty);
        }
        if sheet.merges.iter().any(|m| m.intersects(&range)) {
            return Err(SortRefusal::Merged);
        }
        let by_row = options.by_row;
        // Whole columns (rows) sort as far as there is data.
        let range = match sheet.used_range() {
            Some(used) if by_row => {
                if used.last.col < range.first.col {
                    return Err(SortRefusal::Empty);
                }
                CellRange::new(
                    range.first,
                    CellRef::new(range.last.row, range.last.col.min(used.last.col)),
                )
            }
            Some(used) => {
                if used.last.row < range.first.row {
                    return Err(SortRefusal::Empty);
                }
                CellRange::new(
                    range.first,
                    CellRef::new(range.last.row.min(used.last.row), range.last.col),
                )
            }
            None => return Err(SortRefusal::Empty),
        };
        let noted: Vec<CellRef> = sheet
            .comments
            .keys()
            .copied()
            .filter(|at| range.contains(*at))
            .collect();
        if noted.iter().any(|at| sheet.comments[at].threaded) {
            return Err(SortRefusal::Threaded);
        }
        // The things that move (rows, or columns) and the cells across them.
        let (items, across) = if by_row {
            (
                range.first.col..=range.last.col,
                range.first.row..=range.last.row,
            )
        } else {
            (
                range.first.row..=range.last.row,
                range.first.col..=range.last.col,
            )
        };
        let at = |item: u32, other: u32| -> CellRef {
            if by_row {
                CellRef::new(other, item)
            } else {
                CellRef::new(item, other)
            }
        };
        // Rows a filter hides stay where they are, as in Excel.
        let filtered = sheet
            .auto_filter
            .as_ref()
            .filter(|_| !by_row)
            .map(|f| &f.hidden);
        let moving: Vec<u32> = items
            .filter(|item| !filtered.is_some_and(|hidden| hidden.contains(item)))
            .collect();
        let key_at = |item: u32, level: &SortLevel| -> Option<Value> {
            sheet
                .cell(at(item, level.key))
                .map(|c| c.value.clone())
                .filter(|v| *v != Value::Empty)
        };
        let mut order: Vec<(u32, Vec<Option<Value>>)> = moving
            .iter()
            .map(|&item| (item, levels.iter().map(|l| key_at(item, l)).collect()))
            .collect();
        order.sort_by(|(_, a), (_, b)| {
            for (level, (x, y)) in levels.iter().zip(a.iter().zip(b)) {
                let result = compare(x.as_ref(), y.as_ref(), level, options.case_sensitive);
                if result != Ordering::Equal {
                    return result;
                }
            }
            Ordering::Equal
        });
        let mut cells = Vec::new();
        let mut comments = Vec::new();
        for (to, (from, _)) in moving.iter().zip(&order) {
            for other in across.clone() {
                let now = sheet.comments.get(&at(*to, other));
                let moved = sheet.comments.get(&at(*from, other));
                if now != moved {
                    comments.push((at(*to, other), moved.cloned()));
                }
            }
            let distance = i64::from(*to) - i64::from(*from);
            for other in across.clone() {
                let cell = sheet.cell(at(*from, other)).cloned().map(|mut c| {
                    if let Some(formula) = &c.formula {
                        let shifted = if by_row {
                            crate::formula::shift(formula, 0, distance)
                        } else {
                            crate::formula::shift(formula, distance, 0)
                        };
                        c.formula = Some(Arc::from(shifted));
                    }
                    c
                });
                let place = at(*to, other);
                // A moved cell sits at its new column in its row.
                let cell = cell.map(|mut c| {
                    c.col = place.col;
                    c
                });
                let current = sheet.cell(place);
                if current != cell.as_ref() {
                    cells.push((place, cell));
                }
            }
        }
        // Links on one cell move with their row (or column).
        let mut target: std::collections::HashMap<u32, u32> = std::collections::HashMap::new();
        for (to, (from, _)) in moving.iter().zip(&order) {
            if to != from {
                target.insert(*from, *to);
            }
        }
        let mut links = None;
        if !target.is_empty() && !sheet.links().is_empty() {
            let mut changed = false;
            let moved: Vec<crate::link::Hyperlink> = sheet
                .links()
                .iter()
                .map(|link| {
                    let cell = link.range.first;
                    if link.range.first == link.range.last && range.contains(cell) {
                        let (item, other) = if by_row {
                            (cell.col, cell.row)
                        } else {
                            (cell.row, cell.col)
                        };
                        if let Some(to) = target.get(&item) {
                            changed = true;
                            return crate::link::Hyperlink {
                                range: CellRange::single(at(*to, other)),
                                ..link.clone()
                            };
                        }
                    }
                    link.clone()
                })
                .collect();
            if changed {
                links = Some(moved);
            }
        }
        Ok(Sorted {
            range,
            cells,
            comments,
            links,
        })
    }
}

/// The order of two sort keys at one level. Empty (`None`) goes last either
/// way.
fn compare(a: Option<&Value>, b: Option<&Value>, level: &SortLevel, case: bool) -> Ordering {
    let (a, b) = match (a, b) {
        (None, None) => return Ordering::Equal,
        (None, Some(_)) => return Ordering::Greater,
        (Some(_), None) => return Ordering::Less,
        (Some(a), Some(b)) => (a, b),
    };
    let rank = |v: &Value| match v {
        Value::Number(_) => 0,
        Value::Text(_) => 1,
        Value::Bool(_) => 2,
        Value::Error(_) | Value::Empty => 3,
    };
    let position = |text: &str, list: &[String]| -> usize {
        list.iter()
            .position(|item| item.to_lowercase() == text.to_lowercase())
            .unwrap_or(usize::MAX)
    };
    let order = rank(a).cmp(&rank(b)).then_with(|| match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.partial_cmp(y).unwrap_or(Ordering::Equal),
        (Value::Text(x), Value::Text(y)) => {
            let by_list = level.custom.as_ref().map_or(Ordering::Equal, |list| {
                position(x, list).cmp(&position(y, list))
            });
            by_list
                .then_with(|| x.to_lowercase().cmp(&y.to_lowercase()))
                // Lower case first, as Excel's "Case sensitive".
                .then_with(|| if case { y.cmp(x) } else { Ordering::Equal })
        }
        (Value::Bool(x), Value::Bool(y)) => x.cmp(y),
        _ => Ordering::Equal,
    });
    if level.descending {
        order.reverse()
    } else {
        order
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{SheetBuilder, SheetKind};

    fn book(rows: &[&[&str]]) -> Workbook {
        let mut sheet = SheetBuilder::new("表", SheetKind::Worksheet);
        for (r, row) in rows.iter().enumerate() {
            for (c, text) in row.iter().enumerate() {
                if text.is_empty() {
                    continue;
                }
                let mut cell = match text.parse::<f64>() {
                    Ok(n) => Cell::new(c as u32, Value::Number(n)),
                    Err(_) => Cell::new(c as u32, Value::Text(Arc::from(*text))),
                };
                if let Some(formula) = text.strip_prefix('=') {
                    cell = Cell::new(c as u32, Value::Number(0.0));
                    cell.formula = Some(Arc::from(formula));
                }
                sheet.push(r as u32, cell);
            }
        }
        Workbook {
            sheets: vec![sheet.finish()],
            ..Workbook::default()
        }
    }

    fn column(book: &Workbook, sorted: &Sorted, col: u32) -> Vec<String> {
        let mut out = Vec::new();
        let mut copy = book.clone();
        copy.set_cells(0, sorted.cells.clone());
        let sheet = &copy.sheets[0];
        for row in sorted.range.first.row..=sorted.range.last.row {
            out.push(match sheet.cell(CellRef::new(row, col)) {
                Some(Cell {
                    formula: Some(f), ..
                }) => format!("={f}"),
                Some(Cell {
                    value: Value::Number(n),
                    ..
                }) => n.to_string(),
                Some(Cell {
                    value: Value::Text(t),
                    ..
                }) => t.to_string(),
                _ => String::new(),
            });
        }
        out
    }

    #[test]
    fn a_header_is_guessed_from_text_over_something_that_is_not_text() {
        // Text over text in the first column, numbers in the second.
        let book = book(&[&["名前", "点"], &["b", "3"], &["a", "2"]]);
        let sheet = &book.sheets[0];
        assert!(sheet.has_header(CellRange::parse("A1:B3").unwrap()));
        // All text, or numbers in the first row, is no header.
        let text = self::book(&[&["x", "y"], &["b", "c"], &["a", "d"]]);
        assert!(!text.sheets[0].has_header(CellRange::parse("A1:B3").unwrap()));
        let numbers = self::book(&[&["1", "y"], &["2", "3"]]);
        assert!(!numbers.sheets[0].has_header(CellRange::parse("A1:B2").unwrap()));
        // A single row has none.
        assert!(!sheet.has_header(CellRange::parse("A1:B1").unwrap()));
    }

    #[test]
    fn rows_sort_by_a_column_with_blanks_last() {
        let book = book(&[
            &["名前", "点", "倍"],
            &["b", "3", "=B2*2"],
            &["A", "", "=B3*2"],
            &["c", "1", "=B4*2"],
            &["a", "2", "=B5*2"],
        ]);
        let sheet = &book.sheets[0];
        let region = sheet.current_region(CellRef::parse("B3").unwrap());
        assert_eq!(region, CellRange::parse("A1:C5").unwrap());
        assert!(sheet.has_header(region));
        let data = CellRange::parse("A2:C5").unwrap();
        let up = book.sort_rows(0, data, 1, false).unwrap();
        assert_eq!(column(&book, &up, 1), ["1", "2", "3", ""]);
        assert_eq!(column(&book, &up, 0), ["c", "a", "b", "A"]);
        // Formulas move with their row and keep pointing at it.
        assert_eq!(column(&book, &up, 2), ["=B2*2", "=B3*2", "=B4*2", "=B5*2"]);
        let down = book.sort_rows(0, data, 1, true).unwrap();
        assert_eq!(column(&book, &down, 1), ["3", "2", "1", ""]);
        // Text ignores letter case and keeps the order of equals.
        let by_name = book.sort_rows(0, data, 0, false).unwrap();
        assert_eq!(column(&book, &by_name, 0), ["A", "a", "b", "c"]);
    }

    #[test]
    fn mixed_values_and_merged_cells() {
        let mut book = book(&[&["x"], &["2"], &["TRUE"], &["1"]]);
        book.sheets[0]
            .merges
            .push(CellRange::parse("A1:B1").unwrap());
        assert_eq!(
            book.sort_rows(0, CellRange::parse("A1:A4").unwrap(), 0, false),
            Err(SortRefusal::Merged)
        );
        book.sheets[0].merges.clear();
        let sorted = book
            .sort_rows(0, CellRange::parse("A1:A4").unwrap(), 0, false)
            .unwrap();
        assert_eq!(column(&book, &sorted, 0), ["1", "2", "TRUE", "x"]);
    }

    fn cells_of(book: &Workbook, sorted: &Sorted, range: &str) -> Vec<String> {
        let mut copy = book.clone();
        copy.set_cells(0, sorted.cells.clone());
        let range = CellRange::parse(range).unwrap();
        let mut out = Vec::new();
        for row in range.first.row..=range.last.row {
            for col in range.first.col..=range.last.col {
                out.push(match copy.sheets[0].cell(CellRef::new(row, col)) {
                    Some(Cell {
                        formula: Some(f), ..
                    }) => format!("={f}"),
                    Some(Cell {
                        value: Value::Number(n),
                        ..
                    }) => n.to_string(),
                    Some(Cell {
                        value: Value::Text(t),
                        ..
                    }) => t.to_string(),
                    _ => String::new(),
                });
            }
        }
        out
    }

    #[test]
    fn levels_break_ties_in_turn() {
        let book = book(&[
            &["b", "2", "x"],
            &["a", "2", "y"],
            &["b", "1", "z"],
            &["a", "1", "w"],
        ]);
        let range = CellRange::parse("A1:C4").unwrap();
        let levels = [SortLevel::new(0, false), SortLevel::new(1, true)];
        let sorted = book
            .sort_by(0, range, &levels, SortOptions::default())
            .unwrap();
        // By name, and within a name by the number, largest first.
        assert_eq!(
            cells_of(&book, &sorted, "A1:C4"),
            ["a", "2", "y", "a", "1", "w", "b", "2", "x", "b", "1", "z"]
        );
        // Without levels there is nothing to do.
        assert_eq!(
            book.sort_by(0, range, &[], SortOptions::default()),
            Err(SortRefusal::Empty)
        );
    }

    #[test]
    fn letter_case_and_custom_lists() {
        let book = book(&[&["B"], &["a"], &["A"], &["b"], &["Wed"], &["Mon"], &["Fri"]]);
        let range = CellRange::parse("A1:A4").unwrap();
        let level = [SortLevel::new(0, false)];
        let plain = book
            .sort_by(0, range, &level, SortOptions::default())
            .unwrap();
        // Equal letters keep their order.
        assert_eq!(cells_of(&book, &plain, "A1:A4"), ["a", "A", "B", "b"]);
        let case = SortOptions {
            case_sensitive: true,
            by_row: false,
        };
        let sorted = book.sort_by(0, range, &level, case).unwrap();
        assert_eq!(cells_of(&book, &sorted, "A1:A4"), ["a", "A", "b", "B"]);
        let days: Vec<String> = ["Mon", "Tue", "Wed", "Thu", "Fri"].map(String::from).into();
        let by_day = [SortLevel {
            key: 0,
            descending: false,
            custom: Some(days.clone()),
        }];
        let week = CellRange::parse("A5:A7").unwrap();
        let sorted = book
            .sort_by(0, week, &by_day, SortOptions::default())
            .unwrap();
        assert_eq!(cells_of(&book, &sorted, "A5:A7"), ["Mon", "Wed", "Fri"]);
        // Alphabetically Fri comes first; the list puts it last. Names off
        // the list follow the listed ones.
        let mixed = self::book(&[&["Fri"], &["zzz"], &["Mon"], &["aaa"]]);
        let sorted = mixed
            .sort_by(
                0,
                CellRange::parse("A1:A4").unwrap(),
                &[SortLevel {
                    key: 0,
                    descending: false,
                    custom: Some(days),
                }],
                SortOptions::default(),
            )
            .unwrap();
        assert_eq!(
            cells_of(&mixed, &sorted, "A1:A4"),
            ["Mon", "Fri", "aaa", "zzz"]
        );
    }

    #[test]
    fn columns_sort_left_to_right_by_a_row() {
        let book = book(&[
            &["c", "a", "b"],
            &["3", "1", "2"],
            &["=A2*2", "=B2*2", "=C2*2"],
        ]);
        let range = CellRange::parse("A1:C3").unwrap();
        let sorted = book
            .sort_by(
                0,
                range,
                &[SortLevel::new(1, false)],
                SortOptions {
                    case_sensitive: false,
                    by_row: true,
                },
            )
            .unwrap();
        assert_eq!(
            cells_of(&book, &sorted, "A1:C3"),
            ["a", "b", "c", "1", "2", "3", "=A2*2", "=B2*2", "=C2*2"]
        );
    }

    #[test]
    fn notes_travel_with_their_columns_and_rows() {
        let mut book = book(&[&["c", "a", "b"], &["3", "1", "2"]]);
        book.sheets[0].comments.insert(
            CellRef::parse("A2").unwrap(),
            crate::comment::Comment::note("x", "three"),
        );
        let sorted = book
            .sort_by(
                0,
                CellRange::parse("A1:C2").unwrap(),
                &[SortLevel::new(1, false)],
                SortOptions {
                    case_sensitive: false,
                    by_row: true,
                },
            )
            .unwrap();
        let moved: Vec<CellRef> = sorted
            .comments
            .iter()
            .filter(|(_, c)| c.is_some())
            .map(|(at, _)| *at)
            .collect();
        assert_eq!(moved, [CellRef::parse("C2").unwrap()]);
        assert!(
            sorted
                .comments
                .iter()
                .any(|(at, c)| *at == CellRef::parse("A2").unwrap() && c.is_none())
        );
    }

    fn link_cells(sorted: &Sorted, sheet: &Sheet) -> Vec<(String, String)> {
        let links = sorted
            .links
            .clone()
            .unwrap_or_else(|| sheet.links().to_vec());
        let mut out: Vec<(String, String)> = links
            .iter()
            .map(|l| {
                (
                    l.range.first.to_string(),
                    l.location.clone().unwrap_or_default(),
                )
            })
            .collect();
        out.sort();
        out
    }

    #[test]
    fn links_travel_with_their_rows() {
        use crate::link::Hyperlink;
        let mut book = book(&[&["b", "2"], &["a", "1"], &["c", "3"]]);
        book.sheets[0].set_links(vec![
            Hyperlink::to_place(CellRef::parse("A1").unwrap(), "x!A1"),
            Hyperlink::to_place(CellRef::parse("B3").unwrap(), "x!A3"),
        ]);
        let sorted = book
            .sort_by(
                0,
                CellRange::parse("A1:B3").unwrap(),
                &[SortLevel::new(0, false)],
                SortOptions::default(),
            )
            .unwrap();
        // "b" goes from row 1 to row 2, "c" stays in row 3.
        assert_eq!(
            link_cells(&sorted, &book.sheets[0]),
            [
                ("A2".to_owned(), "x!A1".to_owned()),
                ("B3".to_owned(), "x!A3".to_owned())
            ]
        );
        // A sort that changes nothing leaves the links alone.
        let again = book
            .sort_by(
                0,
                CellRange::parse("A2:B2").unwrap(),
                &[SortLevel::new(0, false)],
                SortOptions::default(),
            )
            .unwrap();
        assert!(again.links.is_none());
    }

    #[test]
    fn links_travel_with_their_columns_and_a_wide_link_stays() {
        use crate::link::Hyperlink;
        let mut book = book(&[&["c", "a", "b"], &["3", "1", "2"], &["", "", ""]]);
        let mut wide = Hyperlink::to_place(CellRef::parse("A3").unwrap(), "x!Z9");
        wide.range = CellRange::parse("A3:B3").unwrap();
        book.sheets[0].set_links(vec![
            Hyperlink::to_place(CellRef::parse("A2").unwrap(), "x!A2"),
            wide,
        ]);
        let sorted = book
            .sort_by(
                0,
                CellRange::parse("A1:C3").unwrap(),
                &[SortLevel::new(0, false)],
                SortOptions {
                    case_sensitive: false,
                    by_row: true,
                },
            )
            .unwrap();
        let links = sorted.links.unwrap();
        // "c" goes from column A to column C; the two-cell link stays.
        assert!(
            links
                .iter()
                .any(|l| l.range == CellRange::parse("C2").unwrap())
        );
        assert!(
            links
                .iter()
                .any(|l| l.range == CellRange::parse("A3:B3").unwrap())
        );
        assert_eq!(links.len(), 2);
    }

    #[test]
    fn a_link_in_a_row_a_filter_hides_stays() {
        use crate::link::Hyperlink;
        let mut book = book(&[&["c"], &["b"], &["a"]]);
        book.sheets[0].set_links(vec![
            Hyperlink::to_place(CellRef::parse("A1").unwrap(), "x!A1"),
            Hyperlink::to_place(CellRef::parse("A2").unwrap(), "x!A2"),
        ]);
        book.sheets[0].auto_filter = Some(crate::filter::AutoFilter {
            range: CellRange::parse("A1:A3").unwrap(),
            columns: Default::default(),
            rules: Default::default(),
            others: Default::default(),
            hidden: [1u32].into_iter().collect(),
        });
        let sorted = book
            .sort_by(
                0,
                CellRange::parse("A1:A3").unwrap(),
                &[SortLevel::new(0, false)],
                SortOptions::default(),
            )
            .unwrap();
        // Row 2 (index 1) is hidden: it and its link stay, the rest swap.
        assert_eq!(
            link_cells(&sorted, &book.sheets[0]),
            [
                ("A2".to_owned(), "x!A2".to_owned()),
                ("A3".to_owned(), "x!A1".to_owned())
            ]
        );
    }
}
