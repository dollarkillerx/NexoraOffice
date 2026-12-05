//! Inserting and deleting cells: Excel's "Insert cells" (shift cells right
//! or down) and "Delete cells" (shift cells left or up).
//!
//! Whole rows and columns are [`crate::structure`]; here only the cells of
//! a band move. Shifting down at row `r` by `n` in columns `b0..=b1` moves
//! every cell of those columns from row `r` on `n` rows down (or, for a
//! delete, takes rows `r..r+n` of those columns away and moves what is
//! below up). The other columns stay.
//!
//! What follows the cells, as for whole lines: formulas anywhere in the
//! workbook, defined names, conditional formats, list rules, notes, links,
//! merged areas, the print area and the autofilter. A reference to a range
//! that lies wholly inside the band follows it (a range that loses some of
//! its cells shrinks, one that gains some inside it grows); one that lies
//! partly outside the band stays where it is, as in Excel. Row heights,
//! column widths, pictures and charts are not cells and stay.
//!
//! Some cases are refused, with the reason in [`ShiftRefusal`]: a merged
//! area the change would cut in two, an autofilter it would cut or that
//! hides rows, cells that would be pushed off the sheet, and what the
//! sheet holds that does not follow lines either (tables, pivot tables).

use crate::address::{CellRange, CellRef, MAX_COLUMNS, MAX_ROWS};
use crate::model::{Cell, Value, Workbook};
use crate::structure::{End, Lines, adjust_with};

/// Cells of a band moved: rows of the band's columns go down or up
/// (`lines.columns == false`), or columns of the band's rows go right or
/// left (`lines.columns == true`). `lines` says where the shift starts and
/// by how many lines; `band` is the span across it, inclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellShift {
    pub lines: Lines,
    pub band: (u32, u32),
}

/// What a range becomes under a shift.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whole {
    /// It stays where it is.
    Same,
    /// It moves, grows or shrinks to this.
    To(CellRange),
    /// All of it is deleted.
    Gone,
    /// The shift cuts it: part of it moves, part does not.
    Split,
}

/// Why cells cannot be inserted or deleted here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShiftRefusal {
    /// The sheet holds something that does not follow (a table, a pivot
    /// table, a chart's data); its kind in the file.
    Holds(String),
    /// Filled cells would be pushed off the sheet.
    Full,
    /// A merged area would be cut in two.
    Merged,
    /// The autofilter would be cut in two, or it hides rows.
    Filter,
}

/// What a shift did, for saving.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shifted {
    /// Places on the sheet whose cell changed: where cells were and where
    /// they are now.
    pub places: Vec<CellRef>,
    /// Formulas (on any sheet) whose text changed.
    pub formulas: Vec<(usize, CellRef)>,
    /// New empty cells that took the format of the one before them.
    pub inherited: usize,
}

impl CellShift {
    /// Insert (or delete) the cells of `range`, moving the cells that
    /// follow it down (or right).
    pub fn new(range: CellRange, columns: bool, insert: bool) -> Self {
        if columns {
            Self {
                lines: Lines {
                    columns: true,
                    at: range.first.col,
                    count: range.cols(),
                    insert,
                },
                band: (range.first.row, range.last.row),
            }
        } else {
            Self {
                lines: Lines {
                    columns: false,
                    at: range.first.row,
                    count: range.rows(),
                    insert,
                },
                band: (range.first.col, range.last.col),
            }
        }
    }

    /// The same change the other way round: what undoes it, as far as
    /// where things are goes.
    pub fn inverse(&self) -> Self {
        Self {
            lines: Lines {
                insert: !self.lines.insert,
                ..self.lines
            },
            band: self.band,
        }
    }

    fn limit(&self) -> u32 {
        if self.lines.columns {
            MAX_COLUMNS
        } else {
            MAX_ROWS
        }
    }

    /// The cells the shift moves or removes: the band from the first line
    /// on to the edge of the sheet.
    pub fn zone(&self) -> CellRange {
        if self.lines.columns {
            CellRange::new(
                CellRef::new(self.band.0, self.lines.at),
                CellRef::new(self.band.1, MAX_COLUMNS - 1),
            )
        } else {
            CellRange::new(
                CellRef::new(self.lines.at, self.band.0),
                CellRef::new(MAX_ROWS - 1, self.band.1),
            )
        }
    }

    /// (across, along) of a cell: the coordinate in the band's direction
    /// and the one that moves.
    fn split(&self, at: CellRef) -> (u32, u32) {
        if self.lines.columns {
            (at.row, at.col)
        } else {
            (at.col, at.row)
        }
    }

    fn join(&self, across: u32, along: u32) -> CellRef {
        if self.lines.columns {
            CellRef::new(across, along)
        } else {
            CellRef::new(along, across)
        }
    }

    /// Where a cell goes; `None` if it is deleted or pushed off the sheet.
    pub fn moved(&self, at: CellRef) -> Option<CellRef> {
        let (across, along) = self.split(at);
        if across < self.band.0 || across > self.band.1 {
            return Some(at);
        }
        Some(self.join(across, self.lines.moved(along)?))
    }

    /// The span of a range across and along the shift.
    fn spans(&self, range: CellRange) -> ((u32, u32), (u32, u32)) {
        let (a, b) = (self.split(range.first), self.split(range.last));
        ((a.0, b.0), (a.1, b.1))
    }

    /// What a range becomes, as one range (for merged areas, a filter and
    /// ranges in formulas).
    pub fn moved_whole(&self, range: CellRange) -> Whole {
        let (across, along) = self.spans(range);
        if across.0 >= self.band.0 && across.1 <= self.band.1 {
            return match self.lines.moved_span(along.0, along.1) {
                None => Whole::Gone,
                Some(span) if span == along => Whole::Same,
                Some((first, last)) => Whole::To(CellRange::new(
                    self.join(across.0, first),
                    self.join(across.1, last),
                )),
            };
        }
        if across.1 < self.band.0 || across.0 > self.band.1 || along.1 < self.lines.at {
            return Whole::Same;
        }
        Whole::Split
    }

    /// What the cells of a range become, as the pieces they end up in: the
    /// part inside the band moves, the rest stays. For sets of cells
    /// (list rules, conditional formats, links).
    pub fn moved_ranges(&self, range: CellRange) -> Vec<CellRange> {
        let (across, along) = self.spans(range);
        let mut out = Vec::new();
        let inner = (across.0.max(self.band.0), across.1.min(self.band.1));
        if inner.0 <= inner.1 {
            if let Some((first, last)) = self.lines.moved_span(along.0, along.1) {
                out.push(CellRange::new(
                    self.join(inner.0, first),
                    self.join(inner.1, last),
                ));
            }
            if across.0 < self.band.0 {
                out.push(CellRange::new(
                    self.join(across.0, along.0),
                    self.join(self.band.0 - 1, along.1),
                ));
            }
            if across.1 > self.band.1 {
                out.push(CellRange::new(
                    self.join(self.band.1 + 1, along.0),
                    self.join(across.1, along.1),
                ));
            }
        } else {
            out.push(range);
        }
        out
    }

    /// A merged area, filter or other range as one range after the shift:
    /// itself when it stays or is cut, `None` when deleted.
    fn moved_or_same(&self, range: CellRange) -> Option<CellRange> {
        match self.moved_whole(range) {
            Whole::Same | Whole::Split => Some(range),
            Whole::To(range) => Some(range),
            Whole::Gone => None,
        }
    }
}

/// A formula with its references moved: a cell or a range inside the
/// band follows the shift, a deleted one is `#REF!`.
pub fn adjust_shift(formula: &str, host: Option<&str>, target: &str, shift: &CellShift) -> String {
    adjust_with(formula, host, target, &|first, last| {
        shift_reference(first, last, shift)
    })
}

fn shift_reference(first: End, last: Option<End>, shift: &CellShift) -> String {
    let cell = |end: &End| -> Option<(u32, bool, u32, bool)> {
        let ((col, col_abs), (row, row_abs)) = (end.col?, end.row?);
        Some((col, col_abs, row, row_abs))
    };
    let render = |col: u32, col_abs: bool, row: u32, row_abs: bool| {
        End {
            col: Some((col, col_abs)),
            row: Some((row, row_abs)),
        }
        .text()
    };
    let Some(last) = last else {
        let Some((col, col_abs, row, row_abs)) = cell(&first) else {
            return first.text();
        };
        return match shift.moved(CellRef::new(row, col)) {
            Some(at) => render(at.col, col_abs, at.row, row_abs),
            None => "#REF!".to_owned(),
        };
    };
    let (Some(a), Some(b)) = (cell(&first), cell(&last)) else {
        return format!("{}:{}", first.text(), last.text());
    };
    let range = CellRange::new(CellRef::new(a.2, a.0), CellRef::new(b.2, b.0));
    let text = || format!("{}:{}", first.text(), last.text());
    match shift.moved_whole(range) {
        Whole::Same | Whole::Split => text(),
        Whole::Gone => "#REF!".to_owned(),
        Whole::To(moved) => {
            // Along the shift each end takes the moved range's near or far
            // edge, in the order the ends were written.
            let (x, y) = if shift.lines.columns {
                (moved.first.col, moved.last.col)
            } else {
                (moved.first.row, moved.last.row)
            };
            let line_of = |end: (u32, bool, u32, bool)| {
                if shift.lines.columns { end.0 } else { end.2 }
            };
            let with = |end: (u32, bool, u32, bool), line: u32| {
                if shift.lines.columns {
                    render(line, end.1, end.2, end.3)
                } else {
                    render(end.0, end.1, line, end.3)
                }
            };
            let (a_line, b_line) = if line_of(a) <= line_of(b) {
                (x, y)
            } else {
                (y, x)
            };
            format!("{}:{}", with(a, a_line), with(b, b_line))
        }
    }
}

impl crate::cond::CondFormat {
    /// After a shift on the sheet `host` is on: the ranges moved and the
    /// formulas followed. `None` when all of its cells are gone.
    pub fn shifted(&self, host: &str, shift: &CellShift) -> Option<crate::cond::CondFormat> {
        let ranges: Vec<CellRange> = self
            .ranges
            .iter()
            .flat_map(|range| shift.moved_ranges(*range))
            .collect();
        if ranges.is_empty() {
            return None;
        }
        let mut moved = crate::cond::CondFormat {
            ranges,
            rules: self.rules.clone(),
        };
        moved.map_formulas(|formula| adjust_shift(formula, Some(host), host, shift));
        Some(moved)
    }
}

impl Workbook {
    /// Why the shift cannot be done on `sheet`, if it cannot.
    pub fn shift_refusal(&self, sheet: usize, shift: &CellShift) -> Option<ShiftRefusal> {
        let target = self.sheets.get(sheet)?;
        if let Some(holds) = &target.structure_blocker {
            return Some(ShiftRefusal::Holds(holds.clone()));
        }
        let zone = shift.zone();
        if shift.lines.insert {
            let far = shift.limit() - shift.lines.count;
            let pushed = target.cells_in(zone).any(|(at, cell)| {
                let along = if shift.lines.columns { at.col } else { at.row };
                along >= far && !cell.is_blank()
            });
            if pushed {
                return Some(ShiftRefusal::Full);
            }
        }
        if target
            .merges
            .iter()
            .any(|m| shift.moved_whole(*m) == Whole::Split)
        {
            return Some(ShiftRefusal::Merged);
        }
        // A merge cut by where the shift starts (its first line before it,
        // its last after) is cut too, for an insert inside it.
        let start = shift.lines.at;
        let cut_inside = |m: &CellRange| {
            let (across, along) = shift.spans(*m);
            across.0 >= shift.band.0
                && across.1 <= shift.band.1
                && along.0 < start
                && along.1 >= start
        };
        if shift.lines.insert && target.merges.iter().any(cut_inside) {
            return Some(ShiftRefusal::Merged);
        }
        if !shift.lines.insert {
            // Deleting lines that cover only part of a merged area.
            let end = start.saturating_add(shift.lines.count);
            let partly = |m: &CellRange| {
                let (across, along) = shift.spans(*m);
                across.0 >= shift.band.0
                    && across.1 <= shift.band.1
                    && along.1 >= start
                    && along.0 < end
                    && (along.0 < start || along.1 >= end)
            };
            if target.merges.iter().any(partly) {
                return Some(ShiftRefusal::Merged);
            }
        }
        if let Some(filter) = &target.auto_filter {
            let touched = filter.range.intersects(&zone);
            let cut = shift.moved_whole(filter.range) == Whole::Split;
            if touched && (cut || !filter.hidden.is_empty() || shift.lines.columns) {
                return Some(ShiftRefusal::Filter);
            }
        }
        None
    }

    /// Do the shift on `sheet`. The caller has checked
    /// [`Workbook::shift_refusal`]. Returns where cells changed and which
    /// formulas were rewritten.
    pub fn shift_cells(&mut self, sheet: usize, shift: &CellShift) -> Shifted {
        let mut done = Shifted::default();
        let Some(target_name) = self.sheets.get(sheet).map(|s| s.name.clone()) else {
            return done;
        };
        // Formulas and names follow, everywhere.
        for name in &mut self.names {
            let host = name
                .local
                .and_then(|i| self.sheets.get(i))
                .map(|s| s.name.clone());
            name.formula = adjust_shift(&name.formula, host.as_deref(), &target_name, shift);
        }
        for (index, host) in self.sheets.iter_mut().enumerate() {
            let name = host.name.clone();
            for rule in &mut host.validations {
                if let crate::validation::ListSource::Formula(formula) = &mut rule.source {
                    *formula = adjust_shift(formula, Some(&name), &target_name, shift);
                }
            }
            if index == sheet {
                continue;
            }
            // Other sheets' conditional formats may name this one.
            for format in &mut host.cond_formats {
                format.map_formulas(|f| adjust_shift(f, Some(&name), &target_name, shift));
            }
        }
        for (index, host) in self.sheets.iter_mut().enumerate() {
            let name = host.name.clone();
            for row in host.rows_mut().iter_mut() {
                for cell in &mut row.cells {
                    let Some(formula) = &cell.formula else {
                        continue;
                    };
                    let adjusted = adjust_shift(formula, Some(&name), &target_name, shift);
                    if adjusted != **formula {
                        cell.formula = Some(adjusted.into());
                        done.formulas
                            .push((index, CellRef::new(row.index, cell.col)));
                    }
                }
            }
        }
        let host = &mut self.sheets[sheet];
        // The cells of the zone, taken out and put back where they go.
        let zone = shift.zone();
        let moving: Vec<(CellRef, Cell)> = host
            .cells_in(zone)
            .map(|(at, cell)| (at, cell.clone()))
            .collect();
        // What an inserted cell takes: the format of the cell before it.
        let mut formats: Vec<(u32, u32)> = Vec::new();
        if shift.lines.insert && shift.lines.at > 0 {
            for across in shift.band.0..=shift.band.1 {
                let before = shift.join(across, shift.lines.at - 1);
                if let Some(cell) = host.cell(before).filter(|c| c.style != 0)
                    && formats.len() < 200_000
                {
                    formats.push((across, cell.style));
                }
                if across - shift.band.0 > 20_000 {
                    break;
                }
            }
        }
        for (at, _) in &moving {
            host.put(*at, None);
            done.places.push(*at);
        }
        for (at, cell) in moving {
            if let Some(to) = shift.moved(at) {
                host.put(to, Some(cell));
                done.places.push(to);
            }
        }
        if shift.lines.insert {
            for &(across, style) in &formats {
                for along in shift.lines.at..shift.lines.at + shift.lines.count {
                    let at = shift.join(across, along);
                    let mut cell = Cell::new(at.col, Value::Empty);
                    cell.style = style;
                    host.put(at, Some(cell));
                    done.places.push(at);
                    done.inherited += 1;
                }
            }
        }
        done.places.sort_unstable();
        done.places.dedup();

        host.merges = host
            .merges
            .iter()
            .filter_map(|m| shift.moved_or_same(*m))
            .filter(|m| m.first != m.last)
            .collect();
        host.comments = std::mem::take(&mut host.comments)
            .into_iter()
            .filter_map(|(at, comment)| Some((shift.moved(at)?, comment)))
            .collect();
        host.validations = std::mem::take(&mut host.validations)
            .into_iter()
            .filter_map(|mut rule| {
                rule.ranges = rule
                    .ranges
                    .iter()
                    .flat_map(|range| shift.moved_ranges(*range))
                    .collect();
                (!rule.ranges.is_empty()).then_some(rule)
            })
            .collect();
        let name = host.name.clone();
        host.cond_formats = std::mem::take(&mut host.cond_formats)
            .iter()
            .filter_map(|format| format.shifted(&name, shift))
            .collect();
        let links: Vec<_> = host
            .links()
            .iter()
            .flat_map(|link| {
                shift
                    .moved_ranges(link.range)
                    .into_iter()
                    .map(|range| crate::link::Hyperlink {
                        range,
                        ..link.clone()
                    })
            })
            .collect();
        host.set_links(links);
        if let Some(filter) = &mut host.auto_filter {
            match shift.moved_or_same(filter.range) {
                Some(range) => filter.range = range,
                None => host.auto_filter = None,
            }
        }
        host.print_area = host
            .print_area
            .iter()
            .filter_map(|area| shift.moved_or_same(*area))
            .collect();
        host.refresh();
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{SheetBuilder, SheetKind};
    use std::sync::Arc;

    fn at(text: &str) -> CellRef {
        CellRef::parse(text).unwrap()
    }

    fn range(text: &str) -> CellRange {
        CellRange::parse(text).unwrap()
    }

    fn num(col: u32, n: f64) -> Cell {
        Cell::new(col, Value::Number(n))
    }

    fn formula(col: u32, text: &str) -> Cell {
        let mut cell = Cell::new(col, Value::Number(0.0));
        cell.formula = Some(Arc::from(text));
        cell
    }

    /// A1:C4 with numbers 1..12, a sum in E1 over B1:B4 and one in E2
    /// over A1:C1.
    fn book() -> Workbook {
        let mut sheet = SheetBuilder::new("表", SheetKind::Worksheet);
        for row in 0..4u32 {
            for col in 0..3u32 {
                sheet.push(row, num(col, f64::from(row * 3 + col + 1)));
            }
        }
        sheet.push(0, formula(4, "SUM(B1:B4)"));
        sheet.push(1, formula(4, "SUM(A1:C1)"));
        sheet.push(2, formula(4, "B3+A3"));
        let mut other = SheetBuilder::new("他", SheetKind::Worksheet);
        other.push(0, formula(0, "表!B4+表!A4"));
        Workbook {
            sheets: vec![sheet.finish(), other.finish()],
            ..Workbook::default()
        }
    }

    fn value(book: &Workbook, cell: &str) -> Option<f64> {
        match book.sheets[0].cell(at(cell))?.value {
            Value::Number(n) => Some(n),
            _ => None,
        }
    }

    #[test]
    fn cells_move_down_inside_the_band_only() {
        let mut book = book();
        let shift = CellShift::new(range("B2:B3"), false, true);
        assert_eq!(book.shift_refusal(0, &shift), None);
        book.shift_cells(0, &shift);
        // B2 and B3 are empty now, B4 (the old B2) is 5.
        assert!(book.sheets[0].cell(at("B2")).is_none());
        assert!(book.sheets[0].cell(at("B3")).is_none());
        assert_eq!(value(&book, "B4"), Some(5.0));
        assert_eq!(value(&book, "B6"), Some(11.0));
        // Column A and C did not move.
        assert_eq!(value(&book, "A2"), Some(4.0));
        assert_eq!(value(&book, "C4"), Some(12.0));
        // A reference inside the band follows, a range inside it grows.
        let f = |c: &str| {
            book.sheets[0]
                .cell(at(c))
                .and_then(|c| c.formula.clone())
                .map(|f| f.to_string())
        };
        assert_eq!(f("E1").as_deref(), Some("SUM(B1:B6)"));
        // A range across the band stays, a cell outside it stays.
        assert_eq!(f("E2").as_deref(), Some("SUM(A1:C1)"));
        assert_eq!(f("E3").as_deref(), Some("B5+A3"));
        // Other sheets follow.
        assert_eq!(
            book.sheets[1].cell(at("A1")).unwrap().formula.as_deref(),
            Some("表!B6+表!A4")
        );
    }

    #[test]
    fn deleting_cells_moves_up_and_breaks_lost_references() {
        let mut book = book();
        let shift = CellShift::new(range("B2:B3"), false, false);
        book.shift_cells(0, &shift);
        assert_eq!(value(&book, "B2"), Some(11.0));
        assert!(book.sheets[0].cell(at("B3")).is_none());
        assert_eq!(value(&book, "A3"), Some(7.0));
        let f = |c: &str| {
            book.sheets[0]
                .cell(at(c))
                .and_then(|c| c.formula.clone())
                .map(|f| f.to_string())
        };
        assert_eq!(f("E1").as_deref(), Some("SUM(B1:B2)"));
        // B3 was deleted.
        assert_eq!(f("E3").as_deref(), Some("#REF!+A3"));
    }

    #[test]
    fn columns_shift_right_and_left_in_a_row_band() {
        let mut book = book();
        let shift = CellShift::new(range("A2:B2"), true, true);
        book.shift_cells(0, &shift);
        assert!(book.sheets[0].cell(at("A2")).is_none());
        assert_eq!(value(&book, "C2"), Some(4.0));
        assert_eq!(value(&book, "D2"), Some(5.0));
        assert_eq!(value(&book, "E2"), Some(6.0));
        // The formula in E2 went to G2 and still sums what moved.
        assert_eq!(
            book.sheets[0].cell(at("G2")).unwrap().formula.as_deref(),
            Some("SUM(A1:C1)")
        );
        let mut back = book.clone();
        back.shift_cells(0, &CellShift::new(range("A2:B2"), true, false));
        assert_eq!(value(&back, "A2"), Some(4.0));
        assert_eq!(value(&back, "C2"), Some(6.0));
    }

    #[test]
    fn merges_notes_rules_links_and_filters_follow() {
        let mut builder = SheetBuilder::new("表", SheetKind::Worksheet);
        for row in 0..8u32 {
            builder.push(row, num(0, f64::from(row)));
        }
        builder.merge(range("A6:B7"));
        builder
            .comments
            .insert(at("A5"), crate::comment::Comment::note("me", "note"));
        builder.validations.push(crate::validation::Validation {
            ranges: vec![range("A1:A8")],
            source: crate::validation::ListSource::Items(vec!["a".into()]),
            allow_blank: true,
            show_arrow: true,
            show_error: true,
            style: crate::validation::ErrorStyle::Stop,
            error_title: String::new(),
            error: String::new(),
            allow: crate::validation::Allow::List,
            ..Default::default()
        });
        builder.hyperlinks.push(crate::link::Hyperlink::to_address(
            at("A5"),
            "https://a.example",
        ));
        let mut book = Workbook {
            sheets: vec![builder.finish()],
            ..Workbook::default()
        };
        // The merge covers A:B: a shift of column A only would cut it.
        let narrow = CellShift::new(range("A3:A3"), false, true);
        assert_eq!(book.shift_refusal(0, &narrow), Some(ShiftRefusal::Merged));
        // A shift of both columns moves it whole.
        let wide = CellShift::new(range("A3:B3"), false, true);
        assert_eq!(book.shift_refusal(0, &wide), None);
        book.shift_cells(0, &wide);
        assert_eq!(book.sheets[0].merges, vec![range("A7:B8")]);
        assert!(book.sheets[0].comments.contains_key(&at("A6")));
        assert_eq!(book.sheets[0].links()[0].range, CellRange::single(at("A6")));
        // The rule's range grew by the row inserted inside it.
        assert_eq!(book.sheets[0].validations[0].ranges, vec![range("A1:A9")]);
        // Deleting part of a merge is refused too.
        let part = CellShift::new(range("A7:B7"), false, false);
        assert_eq!(book.shift_refusal(0, &part), Some(ShiftRefusal::Merged));
    }

    #[test]
    fn a_rule_across_the_band_is_cut_into_pieces() {
        let shift = CellShift::new(range("B2:B2"), false, true);
        let pieces = shift.moved_ranges(range("A1:C4"));
        assert_eq!(pieces, vec![range("B1:B5"), range("A1:A4"), range("C1:C4")]);
        assert_eq!(shift.moved_whole(range("A1:C4")), Whole::Split);
        assert_eq!(shift.moved_whole(range("A1:C1")), Whole::Same);
    }

    #[test]
    fn filled_cells_are_not_pushed_off_the_sheet() {
        let mut builder = SheetBuilder::new("表", SheetKind::Worksheet);
        builder.push(MAX_ROWS - 1, num(0, 1.0));
        let book = Workbook {
            sheets: vec![builder.finish()],
            ..Workbook::default()
        };
        let shift = CellShift::new(range("A1:A1"), false, true);
        assert_eq!(book.shift_refusal(0, &shift), Some(ShiftRefusal::Full));
        let other = CellShift::new(range("B1:B1"), false, true);
        assert_eq!(book.shift_refusal(0, &other), None);
    }

    #[test]
    fn inserted_cells_take_the_format_before_them() {
        let mut builder = SheetBuilder::new("表", SheetKind::Worksheet);
        let mut styled = num(0, 1.0);
        styled.style = 2;
        builder.push(0, styled);
        builder.push(1, num(0, 2.0));
        let mut book = Workbook {
            sheets: vec![builder.finish()],
            ..Workbook::default()
        };
        let done = book.shift_cells(0, &CellShift::new(range("A2:A2"), false, true));
        assert_eq!(done.inherited, 1);
        assert_eq!(book.sheets[0].cell(at("A2")).unwrap().style, 2);
        assert!(book.sheets[0].cell(at("A2")).unwrap().is_blank());
        assert_eq!(value(&book, "A3"), Some(2.0));
    }
}
