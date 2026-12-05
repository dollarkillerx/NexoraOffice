//! What the status bar says about a selection: the average, the count and
//! the sum, as Excel does. Only the cells that are stored are visited (a
//! selected column of a million rows with a thousand cells costs a
//! thousand), and the work is bounded.

use crate::address::CellRange;
use crate::model::{Value, Workbook};

/// The most stored cells one count looks at; a selection with more says
/// nothing rather than make the window wait.
pub const MAX_VISITED: usize = 4_000_000;

/// Numbers, count and sum of a selection.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Stats {
    /// Cells with a value or a formula.
    pub count: u64,
    /// Cells holding numbers.
    pub numbers: u64,
    pub sum: f64,
}

impl Stats {
    /// The average of the numbers; `None` when there are none.
    pub fn average(&self) -> Option<f64> {
        (self.numbers > 0).then(|| self.sum / self.numbers as f64)
    }
}

impl Workbook {
    /// Count and add up what is in `range` of a sheet. Rows hidden by a
    /// filter are left out, as Excel leaves them. `None` when the sheet
    /// does not exist or `range` holds more than [`MAX_VISITED`] stored
    /// cells.
    pub fn statistics(&self, sheet: usize, range: CellRange) -> Option<Stats> {
        let target = self.sheets.get(sheet)?;
        let filtered = target.auto_filter.is_some();
        let mut stats = Stats::default();
        let mut visited = 0usize;
        let mut hidden_row: Option<(u32, bool)> = None;
        for (at, cell) in target.cells_in(range) {
            visited += 1;
            if visited > MAX_VISITED {
                return None;
            }
            if cell.is_blank() {
                continue;
            }
            if filtered {
                let hidden = match hidden_row {
                    Some((row, hidden)) if row == at.row => hidden,
                    _ => {
                        let hidden = target.row_sizes.size(at.row) == 0.0;
                        hidden_row = Some((at.row, hidden));
                        hidden
                    }
                };
                if hidden {
                    continue;
                }
            }
            stats.count += 1;
            if let Value::Number(n) = cell.value {
                stats.numbers += 1;
                stats.sum += n;
            }
        }
        Some(stats)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::address::CellRef;
    use crate::model::{Cell, SheetBuilder, SheetKind};

    fn book() -> Workbook {
        let mut sheet = SheetBuilder::new("表", SheetKind::Worksheet);
        sheet.push(0, Cell::new(0, Value::Number(1.0)));
        sheet.push(0, Cell::new(1, Value::Text("abc".into())));
        sheet.push(1, Cell::new(0, Value::Number(2.5)));
        sheet.push(1, Cell::new(1, Value::Bool(true)));
        sheet.push(2, Cell::new(0, Value::Error("#N/A".into())));
        sheet.push(3, Cell::new(0, Value::Empty));
        Workbook {
            sheets: vec![sheet.finish()],
            ..Workbook::default()
        }
    }

    #[test]
    fn mixed_cells_count_numbers_and_add() {
        let book = book();
        let all = book
            .statistics(0, CellRange::parse("A1:B4").unwrap())
            .unwrap();
        assert_eq!((all.count, all.numbers, all.sum), (5, 2, 3.5));
        assert_eq!(all.average(), Some(1.75));
        let text = book
            .statistics(0, CellRange::parse("B1:B1").unwrap())
            .unwrap();
        assert_eq!((text.count, text.average()), (1, None));
        let none = book
            .statistics(0, CellRange::parse("C1:D9").unwrap())
            .unwrap();
        assert_eq!(none, Stats::default());
        assert!(
            book.statistics(3, CellRange::single(CellRef::new(0, 0)))
                .is_none()
        );
    }

    #[test]
    fn a_whole_column_of_a_million_rows_is_quick() {
        let mut sheet = SheetBuilder::new("大", SheetKind::Worksheet);
        for row in 0..200_000u32 {
            sheet.push(row * 5, Cell::new(0, Value::Number(f64::from(row))));
        }
        let book = Workbook {
            sheets: vec![sheet.finish()],
            ..Workbook::default()
        };
        let column = CellRange::new(
            CellRef::new(0, 0),
            CellRef::new(crate::address::MAX_ROWS - 1, 0),
        );
        let start = std::time::Instant::now();
        let stats = book.statistics(0, column).unwrap();
        let took = start.elapsed();
        assert_eq!(stats.count, 200_000);
        assert_eq!(stats.sum, 199_999.0 * 200_000.0 / 2.0);
        assert!(took.as_millis() < 500, "{took:?}");
    }
}
