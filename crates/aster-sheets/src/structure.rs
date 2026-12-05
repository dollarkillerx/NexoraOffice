//! Inserting and deleting rows and columns: what moves, in the sheet and in
//! every formula that refers to it.
//!
//! References follow the cells they point at, as in Excel: inserting moves
//! every reference at or past the insertion point, absolute or not;
//! deleting makes a reference to a deleted cell `#REF!` and shrinks a range
//! that loses some of its lines.

use std::sync::Arc;

use crate::address::{CellRange, CellRef, MAX_COLUMNS, MAX_ROWS, column_index, column_name};

/// Rows or columns inserted or deleted on one sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lines {
    pub columns: bool,
    /// The first line, from 0.
    pub at: u32,
    pub count: u32,
    /// Inserted (`true`) or deleted.
    pub insert: bool,
}

impl Lines {
    fn limit(&self) -> u32 {
        if self.columns { MAX_COLUMNS } else { MAX_ROWS }
    }

    /// Where line `index` goes; `None` if it is deleted or pushed off the
    /// sheet.
    pub fn moved(&self, index: u32) -> Option<u32> {
        if self.insert {
            if index < self.at {
                return Some(index);
            }
            let moved = index.checked_add(self.count)?;
            (moved < self.limit()).then_some(moved)
        } else if index < self.at {
            Some(index)
        } else if index < self.at + self.count {
            None
        } else {
            Some(index - self.count)
        }
    }

    /// A span of lines `first..=last` after the change; `None` if all of it
    /// is deleted. Inserting inside the span widens it.
    pub fn moved_span(&self, first: u32, last: u32) -> Option<(u32, u32)> {
        if self.insert {
            let first = self.moved(first).unwrap_or(first);
            let last = self.moved(last).unwrap_or(self.limit() - 1);
            return Some((first, last));
        }
        let end = self.at + self.count;
        if first >= self.at && last < end {
            return None;
        }
        let first = if first >= self.at && first < end {
            self.at
        } else {
            self.moved(first)?
        };
        let last = if last >= self.at && last < end {
            self.at.checked_sub(1)?
        } else {
            self.moved(last)?
        };
        Some((first, last))
    }

    /// A range after the change; `None` if it is deleted.
    pub fn moved_range(&self, range: CellRange) -> Option<CellRange> {
        if self.columns {
            let (first, last) = self.moved_span(range.first.col, range.last.col)?;
            Some(CellRange::new(
                CellRef::new(range.first.row, first),
                CellRef::new(range.last.row, last),
            ))
        } else {
            let (first, last) = self.moved_span(range.first.row, range.last.row)?;
            Some(CellRange::new(
                CellRef::new(first, range.first.col),
                CellRef::new(last, range.last.col),
            ))
        }
    }
}

/// One end of a reference as written: a cell (`$B3`), a whole column
/// (`B`) or a whole row (`3`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct End {
    pub(crate) col: Option<(u32, bool)>,
    pub(crate) row: Option<(u32, bool)>,
}

impl End {
    pub(crate) fn text(&self) -> String {
        let mut out = String::new();
        if let Some((col, absolute)) = self.col {
            if absolute {
                out.push('$');
            }
            out.push_str(&column_name(col));
        }
        if let Some((row, absolute)) = self.row {
            if absolute {
                out.push('$');
            }
            out.push_str(&(row + 1).to_string());
        }
        out
    }

    fn line(&self, columns: bool) -> Option<u32> {
        if columns {
            self.col.map(|(c, _)| c)
        } else {
            self.row.map(|(r, _)| r)
        }
    }

    fn with_line(mut self, columns: bool, line: u32) -> Self {
        if columns {
            if let Some((_, absolute)) = self.col {
                self.col = Some((line, absolute));
            }
        } else if let Some((_, absolute)) = self.row {
            self.row = Some((line, absolute));
        }
        self
    }
}

/// `$B$3`, `B3`, `B` (a column), `3` (a row).
fn parse_end(text: &str) -> Option<End> {
    let (col_abs, rest) = match text.strip_prefix('$') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let letters = rest.bytes().take_while(u8::is_ascii_alphabetic).count();
    let col = if letters > 0 {
        Some((column_index(&rest[..letters])?, col_abs))
    } else {
        None
    };
    let rest = &rest[letters..];
    let (row_abs, digits) = match rest.strip_prefix('$') {
        Some(digits) => (true, digits),
        None if letters == 0 => (col_abs, rest),
        None => (false, rest),
    };
    let row = if digits.is_empty() {
        None
    } else {
        if !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let row: u32 = digits.parse().ok()?;
        if !(1..=MAX_ROWS).contains(&row) {
            return None;
        }
        Some((row - 1, row_abs))
    };
    let col = if letters == 0 { None } else { col };
    if col.is_none() && row.is_none() {
        return None;
    }
    Some(End { col, row })
}

/// A reference or range after the change, as text; `#REF!` if deleted.
fn adjust_reference(first: End, last: Option<End>, lines: &Lines) -> String {
    let columns = lines.columns;
    let applies = |end: &End| end.line(columns).is_some();
    let Some(last) = last else {
        if !applies(&first) {
            return first.text();
        }
        return match first.line(columns).and_then(|l| lines.moved(l)) {
            Some(line) => first.with_line(columns, line).text(),
            None => "#REF!".to_owned(),
        };
    };
    match (first.line(columns), last.line(columns)) {
        (Some(a), Some(b)) => match lines.moved_span(a.min(b), a.max(b)) {
            Some((x, y)) => {
                let (x, y) = if a <= b { (x, y) } else { (y, x) };
                format!(
                    "{}:{}",
                    first.with_line(columns, x).text(),
                    last.with_line(columns, y).text()
                )
            }
            None => "#REF!".to_owned(),
        },
        _ => format!("{}:{}", first.text(), last.text()),
    }
}

pub(crate) fn is_name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b >= 0x80
}

/// `formula`, in a cell of sheet `host`, with its references to sheet
/// `target` moved for `lines`. References without a sheet name are to
/// `host`; pass `None` for formulas outside any sheet (defined names).
pub fn adjust(formula: &str, host: Option<&str>, target: &str, lines: &Lines) -> String {
    adjust_with(formula, host, target, &|first, last| {
        adjust_reference(first, last, lines)
    })
}

/// As [`adjust`], with the change to a reference or range (as it is
/// written: one end, and the other of a range) given by `change`.
pub(crate) fn adjust_with(
    formula: &str,
    host: Option<&str>,
    target: &str,
    change: &dyn Fn(End, Option<End>) -> String,
) -> String {
    let bytes = formula.as_bytes();
    let mut out = String::with_capacity(formula.len() + 8);
    let mut i = 0;
    // The sheet named right before the next reference, if any, and where
    // its name starts in `out`.
    let mut named: Option<String> = None;
    let mut named_at = 0usize;
    let same = |a: &str| a.eq_ignore_ascii_case(target);
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' {
            let start = i;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'"' {
                    if bytes.get(i + 1) == Some(&b'"') {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            out.push_str(&formula[start..i]);
            named = None;
            continue;
        }
        if b == b'\'' {
            // A quoted sheet name, then '!'.
            let start = i;
            named_at = out.len();
            i += 1;
            let mut name = String::new();
            while i < bytes.len() {
                if bytes[i] == b'\'' {
                    if bytes.get(i + 1) == Some(&b'\'') {
                        name.push('\'');
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                let len = formula[i..].chars().next().map_or(1, char::len_utf8);
                name.push_str(&formula[i..i + len]);
                i += len;
            }
            out.push_str(&formula[start..i]);
            if bytes.get(i) == Some(&b'!') {
                out.push('!');
                i += 1;
                named = Some(name);
            }
            continue;
        }
        if b == b'[' {
            let end = formula[i..].find(']').map_or(bytes.len(), |at| i + at + 1);
            out.push_str(&formula[i..end]);
            i = end;
            named = None;
            continue;
        }
        if is_name_byte(b) || b == b'$' {
            let start = i;
            let preceded =
                start > 0 && (is_name_byte(bytes[start - 1]) || bytes[start - 1] == b']');
            let mut end = i;
            while end < bytes.len() && (is_name_byte(bytes[end]) || bytes[end] == b'$') {
                end += 1;
            }
            let word = &formula[start..end];
            if bytes.get(end) == Some(&b'!') {
                named_at = out.len();
                out.push_str(word);
                out.push('!');
                i = end + 1;
                named = Some(word.to_owned());
                continue;
            }
            let called = bytes.get(end) == Some(&b'(');
            let first = (!preceded && !called).then(|| parse_end(word)).flatten();
            let Some(first) = first else {
                out.push_str(word);
                i = end;
                named = None;
                continue;
            };
            // A range: ':' and a second end.
            let mut last = None;
            let mut stop = end;
            if bytes.get(end) == Some(&b':') {
                let mut second = end + 1;
                while second < bytes.len() && (is_name_byte(bytes[second]) || bytes[second] == b'$')
                {
                    second += 1;
                }
                if let Some(end2) = parse_end(&formula[end + 1..second])
                    && end2.col.is_some() == first.col.is_some()
                    && end2.row.is_some() == first.row.is_some()
                {
                    last = Some(end2);
                    stop = second;
                }
            }
            // A bare number is not a row unless it is a row range.
            let bare_row = first.col.is_none() && last.is_none();
            let qualified = named.is_some();
            let sheet = named.take().or_else(|| host.map(str::to_owned));
            if !bare_row && sheet.as_deref().is_some_and(same) {
                let adjusted = change(first, last);
                // A deleted reference is #REF! alone, without its sheet.
                if qualified && adjusted == "#REF!" {
                    out.truncate(named_at);
                }
                out.push_str(&adjusted);
            } else {
                out.push_str(&formula[start..stop]);
            }
            i = stop;
            continue;
        }
        let len = formula[i..].chars().next().map_or(1, char::len_utf8);
        out.push_str(&formula[i..i + len]);
        i += len;
        named = None;
    }
    out
}

/// What inserted lines took from the line before them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inherited {
    /// Empty cells given the format of their neighbour.
    pub cells: Vec<CellRef>,
    /// The lines were given its height or width.
    pub sized: bool,
    /// The whole-line format they were given, if it had one.
    pub line_style: Option<u32>,
}

/// More formatted cells than this are not copied into inserted lines.
const MAX_INHERITED: usize = 200_000;

impl crate::model::Workbook {
    /// Lines just inserted look like the one before them, as Excel's
    /// "format same as above" (or left): each formatted cell of that line
    /// gives an empty cell with its format, and the line its size.
    pub fn inherit_format(&mut self, sheet: usize, lines: &Lines) -> Inherited {
        let mut out = Inherited::default();
        if !lines.insert || lines.at == 0 {
            return out;
        }
        let Some(target) = self.sheets.get_mut(sheet) else {
            return out;
        };
        let source = lines.at - 1;
        out.line_style = if lines.columns {
            target.column_style(source)
        } else {
            target.row_style(source)
        };
        if let Some(style) = out.line_style {
            for line in lines.at..lines.at + lines.count {
                if lines.columns {
                    target.set_column_style(line, Some(style));
                } else {
                    target.set_row_style(line, Some(style));
                }
            }
        }
        // The other coordinate and the format of each formatted cell.
        let styled: Vec<(u32, u32)> = if lines.columns {
            target
                .rows()
                .iter()
                .filter_map(|row| {
                    let cell = row.cells.iter().find(|c| c.col == source)?;
                    (cell.style != 0).then_some((row.index, cell.style))
                })
                .collect()
        } else {
            target
                .row(source)
                .map(|row| {
                    row.cells
                        .iter()
                        .filter(|c| c.style != 0)
                        .map(|c| (c.col, c.style))
                        .collect()
                })
                .unwrap_or_default()
        };
        let axis = if lines.columns {
            &mut target.columns
        } else {
            &mut target.row_sizes
        };
        let size = axis.size(source);
        if size != axis.size(lines.at) || size != axis.default_size() {
            axis.set(lines.at, lines.at + lines.count, size);
            out.sized = size != axis.default_size();
        }
        if styled.len().saturating_mul(lines.count as usize) > MAX_INHERITED {
            return out;
        }
        let mut cells = Vec::with_capacity(styled.len() * lines.count as usize);
        for line in lines.at..lines.at + lines.count {
            for &(other, style) in &styled {
                let at = if lines.columns {
                    CellRef::new(other, line)
                } else {
                    CellRef::new(line, other)
                };
                let mut cell = crate::model::Cell::new(at.col, crate::model::Value::Empty);
                cell.style = style;
                cells.push((at, Some(cell)));
                out.cells.push(at);
            }
        }
        self.set_cells(sheet, cells);
        out
    }

    /// Insert or delete rows or columns on sheet `sheet`: its cells, merged
    /// areas, sizes, row and column formats and pictures move, and every
    /// formula in the workbook that refers to it follows. Returns the
    /// cells on other sheets whose formulas changed.
    pub fn restructure(&mut self, sheet: usize, lines: &Lines) -> Vec<(usize, CellRef)> {
        let Some(target) = self.sheets.get(sheet).map(|s| s.name.clone()) else {
            return Vec::new();
        };
        let mut others = Vec::new();
        // Defined names follow too; one of a sheet reads like its formulas.
        for name in &mut self.names {
            let host = name
                .local
                .and_then(|i| self.sheets.get(i))
                .map(|s| s.name.clone());
            name.formula = adjust(&name.formula, host.as_deref(), &target, lines);
        }
        for (index, host) in self.sheets.iter_mut().enumerate() {
            let name = host.name.clone();
            // A list read from cells follows them.
            for rule in &mut host.validations {
                if let crate::validation::ListSource::Formula(formula) = &mut rule.source {
                    *formula = adjust(formula, Some(&name), &target, lines);
                }
                // The limits and a custom formula follow too.
                for limit in [&mut rule.first, &mut rule.second] {
                    if !limit.is_empty() {
                        *limit = adjust(limit, Some(&name), &target, lines);
                    }
                }
            }
            for row in host.rows_mut().iter_mut() {
                for cell in &mut row.cells {
                    let Some(formula) = &cell.formula else {
                        continue;
                    };
                    let adjusted = adjust(formula, Some(&name), &target, lines);
                    if adjusted != **formula {
                        cell.formula = Some(adjusted.into());
                        if index != sheet {
                            others.push((index, CellRef::new(row.index, cell.col)));
                        }
                    }
                }
            }
        }
        let host = &mut self.sheets[sheet];
        let rows = std::mem::take(host.rows_mut());
        let mut moved = Vec::with_capacity(rows.len());
        for mut row in rows {
            if lines.columns {
                row.cells = row
                    .cells
                    .into_iter()
                    .filter_map(|mut cell| {
                        cell.col = lines.moved(cell.col)?;
                        Some(cell)
                    })
                    .collect();
                if !row.cells.is_empty() {
                    moved.push(row);
                }
            } else if let Some(index) = lines.moved(row.index) {
                row.index = index;
                moved.push(row);
            }
        }
        *host.rows_mut() = moved;
        host.merges = host
            .merges
            .iter()
            .filter_map(|m| lines.moved_range(*m))
            .filter(|m| m.first != m.last)
            .collect();
        let axis = if lines.columns {
            &mut host.columns
        } else {
            &mut host.row_sizes
        };
        if lines.insert {
            axis.insert(lines.at, lines.count);
        } else {
            axis.remove(lines.at, lines.count);
        }
        host.comments = crate::comment::moved(std::mem::take(&mut host.comments), lines);
        // Links follow their cells; one on deleted cells goes.
        let links: Vec<_> = host.links().iter().filter_map(|l| l.moved(lines)).collect();
        host.set_links(links);
        // List rules follow their cells; a rule left with none goes.
        host.validations = std::mem::take(&mut host.validations)
            .into_iter()
            .filter_map(|mut rule| {
                rule.ranges = rule
                    .ranges
                    .iter()
                    .filter_map(|range| lines.moved_range(*range))
                    .collect();
                (!rule.ranges.is_empty()).then_some(rule)
            })
            .collect();
        // Conditional formats follow their cells; one left with none goes.
        let name = host.name.clone();
        host.cond_formats = std::mem::take(&mut host.cond_formats)
            .iter()
            .filter_map(|format| format.moved(&name, lines))
            .collect();
        // The filter's block and what it filters move with the lines.
        if let Some(filter) = &mut host.auto_filter {
            match lines.moved_range(filter.range) {
                None => host.auto_filter = None,
                Some(range) => {
                    filter.range = range;
                    if lines.columns {
                        filter.columns = std::mem::take(&mut filter.columns)
                            .into_iter()
                            .filter_map(|(col, shown)| Some((lines.moved(col)?, shown)))
                            .collect();
                        filter.rules = std::mem::take(&mut filter.rules)
                            .into_iter()
                            .filter_map(|(col, rule)| Some((lines.moved(col)?, rule)))
                            .collect();
                        filter.others = std::mem::take(&mut filter.others)
                            .into_iter()
                            .filter_map(|col| lines.moved(col))
                            .collect();
                    } else {
                        filter.hidden = std::mem::take(&mut filter.hidden)
                            .into_iter()
                            .filter_map(|row| lines.moved(row))
                            .collect();
                    }
                }
            }
        }
        // The print area follows the lines, widening when lines go in
        // inside it and narrowing when some of it is deleted.
        host.print_area = host
            .print_area
            .iter()
            .filter_map(|area| lines.moved_range(*area))
            .collect();
        host.hidden_sizes = std::mem::take(&mut host.hidden_sizes)
            .into_iter()
            .filter_map(|((columns, line), size)| {
                if columns == lines.columns {
                    Some(((columns, lines.moved(line)?), size))
                } else {
                    Some(((columns, line), size))
                }
            })
            .collect();
        if lines.columns {
            host.column_styles = host
                .column_styles
                .iter()
                .filter_map(|&(first, last, style)| {
                    let (first, last) = lines.moved_span(first, last)?;
                    Some((first, last, style))
                })
                .collect();
        } else {
            host.row_styles = host
                .row_styles
                .iter()
                .filter_map(|&(row, style)| Some((lines.moved(row)?, style)))
                .collect();
        }
        let place = |anchor: &mut crate::model::Anchor| {
            let line = if lines.columns {
                &mut anchor.cell.col
            } else {
                &mut anchor.cell.row
            };
            *line = lines.moved(*line).unwrap_or(lines.at);
        };
        for picture in &mut host.pictures {
            // A chart plots cells: its references follow them too.
            if let Some(chart) = &mut picture.chart {
                let moved = |formula: &str| adjust(formula, None, &target, lines);
                let mut probe = (**chart).clone();
                probe.map_formulas(moved);
                if probe != **chart {
                    *chart = Arc::new(probe);
                }
            }
            match &mut picture.placement {
                crate::model::Placement::TwoCell { from, to } => {
                    place(from);
                    place(to);
                }
                crate::model::Placement::OneCell { from, .. } => place(from),
                crate::model::Placement::Absolute { .. } => {}
            }
        }
        host.refresh();
        others
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(at: u32, count: u32, insert: bool) -> Lines {
        Lines {
            columns: false,
            at,
            count,
            insert,
        }
    }

    fn cols(at: u32, count: u32, insert: bool) -> Lines {
        Lines {
            columns: true,
            at,
            count,
            insert,
        }
    }

    #[test]
    fn inserting_rows_moves_what_is_below() {
        let two_at_row_3 = rows(2, 2, true);
        let host = Some("表");
        assert_eq!(
            adjust("A1+A3+$A$5", host, "表", &two_at_row_3),
            "A1+A5+$A$7"
        );
        assert_eq!(
            adjust("SUM(A1:A10)", host, "表", &two_at_row_3),
            "SUM(A1:A12)"
        );
        assert_eq!(
            adjust("SUM(A3:A10)", host, "表", &two_at_row_3),
            "SUM(A5:A12)"
        );
        // Another sheet's references move only when they name this one.
        assert_eq!(
            adjust("A3+表!A3", Some("他"), "表", &two_at_row_3),
            "A3+表!A5"
        );
        assert_eq!(
            adjust("'My 表'!B4*2", Some("他"), "My 表", &two_at_row_3),
            "'My 表'!B6*2"
        );
        assert_eq!(adjust("SUM(3:4)", host, "表", &two_at_row_3), "SUM(5:6)");
        assert_eq!(adjust("SUM(C:C)", host, "表", &two_at_row_3), "SUM(C:C)");
        // Text, functions and numbers are left alone.
        assert_eq!(
            adjust("IF(A3>3,\"A3\",LOG10(A3))+3", host, "表", &two_at_row_3),
            "IF(A5>3,\"A3\",LOG10(A5))+3"
        );
        assert_eq!(adjust("A3", None, "表", &two_at_row_3), "A3");
        assert_eq!(adjust("表!A3", None, "表", &two_at_row_3), "表!A5");
    }

    #[test]
    fn deleting_rows_shrinks_ranges_and_breaks_lone_references() {
        let row_3_and_4 = rows(2, 2, false);
        let host = Some("表");
        assert_eq!(adjust("A1+A3+A6", host, "表", &row_3_and_4), "A1+#REF!+A4");
        assert_eq!(
            adjust("SUM(A1:A10)", host, "表", &row_3_and_4),
            "SUM(A1:A8)"
        );
        assert_eq!(
            adjust("SUM(A3:A10)", host, "表", &row_3_and_4),
            "SUM(A3:A8)"
        );
        assert_eq!(adjust("SUM(A1:A4)", host, "表", &row_3_and_4), "SUM(A1:A2)");
        assert_eq!(adjust("SUM(A3:B4)", host, "表", &row_3_and_4), "SUM(#REF!)");
        assert_eq!(adjust("SUM(5:6)", host, "表", &row_3_and_4), "SUM(3:4)");
    }

    #[test]
    fn columns_move_the_same_way() {
        let b_inserted = cols(1, 1, true);
        let host = Some("S");
        assert_eq!(adjust("A1+B1+$C$1", host, "S", &b_inserted), "A1+C1+$D$1");
        assert_eq!(adjust("SUM(A:C)", host, "S", &b_inserted), "SUM(A:D)");
        assert_eq!(adjust("SUM(1:1)", host, "S", &b_inserted), "SUM(1:1)");
        let b_deleted = cols(1, 1, false);
        assert_eq!(adjust("A1+B1+C1", host, "S", &b_deleted), "A1+#REF!+B1");
        assert_eq!(
            adjust("XLOOKUP(A1,A:C,C:C)", host, "S", &b_deleted),
            "XLOOKUP(A1,A:B,B:B)"
        );
    }

    #[test]
    fn lines_and_ranges_move() {
        let insert = rows(5, 3, true);
        assert_eq!(insert.moved(4), Some(4));
        assert_eq!(insert.moved(5), Some(8));
        assert_eq!(insert.moved(MAX_ROWS - 1), None);
        let delete = rows(5, 3, false);
        assert_eq!(delete.moved(6), None);
        assert_eq!(delete.moved(8), Some(5));
        let range = CellRange::parse("B3:C12").unwrap();
        assert_eq!(delete.moved_range(range).unwrap().to_string(), "B3:C9");
        assert_eq!(delete.moved_range(CellRange::parse("A6:A8").unwrap()), None);
        assert_eq!(insert.moved_range(range).unwrap().to_string(), "B3:C15");
    }

    #[test]
    fn inserted_lines_take_the_format_of_the_one_before() {
        use crate::model::{Cell, SheetBuilder, SheetKind, Value, Workbook};
        let mut sheet = SheetBuilder::new("表", SheetKind::Worksheet);
        let styled = |col: u32, style: u32| Cell {
            style,
            ..Cell::new(col, Value::Number(1.0))
        };
        sheet.push(0, styled(0, 2));
        sheet.push(0, styled(1, 0));
        sheet.push(0, styled(2, 3));
        sheet.row_sizes.set(0, 1, 30.0);
        let mut book = Workbook {
            sheets: vec![sheet.finish()],
            ..Workbook::default()
        };
        let lines = Lines {
            columns: false,
            at: 1,
            count: 2,
            insert: true,
        };
        book.restructure(0, &lines);
        let inherited = book.inherit_format(0, &lines);
        assert!(inherited.sized);
        assert_eq!(inherited.cells.len(), 4);
        let s = &book.sheets[0];
        let cell = |text: &str| s.cell(CellRef::parse(text).unwrap()).cloned();
        assert_eq!(
            cell("A2").map(|c| (c.style, c.value)),
            Some((2, Value::Empty))
        );
        assert_eq!(cell("C3").map(|c| c.style), Some(3));
        assert!(cell("B2").is_none());
        assert_eq!(s.row_sizes.size(2), 30.0);
        // Nothing before the first line: nothing to take.
        let first = Lines { at: 0, ..lines };
        assert_eq!(book.inherit_format(0, &first), Inherited::default());
    }

    #[test]
    fn the_print_area_follows_inserted_and_deleted_lines() {
        use crate::model::{SheetBuilder, SheetKind, Workbook};

        let area = |text: &str| CellRange::parse(text).unwrap();
        let mut sheet = SheetBuilder::new("S", SheetKind::Worksheet).finish();
        sheet.print_area = vec![area("B3:D6"), area("F10:F12")];
        let mut book = Workbook {
            sheets: vec![sheet],
            ..Workbook::default()
        };
        let areas = |book: &Workbook| book.sheets[0].print_area.clone();
        // Rows in front push both down; inside the first they widen it.
        book.restructure(0, &rows(0, 2, true));
        assert_eq!(areas(&book), [area("B5:D8"), area("F12:F14")]);
        book.restructure(0, &rows(6, 1, true));
        assert_eq!(areas(&book), [area("B5:D9"), area("F13:F15")]);
        // Deleting some of the first narrows it; all of the second ends it.
        book.restructure(0, &rows(4, 2, false));
        assert_eq!(areas(&book), [area("B5:D7"), area("F11:F13")]);
        book.restructure(0, &rows(10, 3, false));
        assert_eq!(areas(&book), [area("B5:D7")]);
        // Columns the same way.
        book.restructure(0, &cols(0, 1, true));
        assert_eq!(areas(&book), [area("C5:E7")]);
        book.restructure(0, &cols(2, 3, false));
        assert!(areas(&book).is_empty(), "all of it deleted: no print area");
        // Lines on another sheet leave it alone.
        book.sheets[0].print_area = vec![area("A1:B2")];
        book.sheets
            .push(SheetBuilder::new("T", SheetKind::Worksheet).finish());
        book.restructure(1, &rows(0, 5, true));
        assert_eq!(areas(&book), [area("A1:B2")]);
    }

    #[test]
    fn a_workbook_moves_cells_merges_sizes_and_formulas() {
        use crate::model::{Cell, SheetBuilder, SheetKind, Value, Workbook};
        use std::sync::Arc;

        let formula = |col: u32, text: &str| {
            let mut cell = Cell::new(col, Value::Empty);
            cell.formula = Some(Arc::from(text));
            cell
        };
        let mut sheet = SheetBuilder::new("表", SheetKind::Worksheet);
        for row in 0..5 {
            sheet.push(row, Cell::new(0, Value::Number(f64::from(row + 1))));
        }
        sheet.push(5, formula(0, "SUM(A1:A5)"));
        sheet.merge(CellRange::parse("B2:C3").unwrap());
        sheet.row_sizes.set(4, 5, 40.0);
        let mut other = SheetBuilder::new("他", SheetKind::Worksheet);
        other.push(0, formula(0, "表!A5*2"));
        let mut book = Workbook {
            sheets: vec![sheet.finish(), other.finish()],
            names: vec![crate::model::DefinedName {
                name: "Total".into(),
                local: None,
                formula: "表!$A$6".into(),
            }],
            ..Workbook::default()
        };
        let changed = book.restructure(
            0,
            &Lines {
                columns: false,
                at: 1,
                count: 2,
                insert: true,
            },
        );
        assert_eq!(changed, [(1, CellRef::new(0, 0))]);
        let s = &book.sheets[0];
        assert_eq!(
            s.cell(CellRef::parse("A1").unwrap()).unwrap().value,
            Value::Number(1.0)
        );
        assert_eq!(
            s.cell(CellRef::parse("A4").unwrap()).unwrap().value,
            Value::Number(2.0)
        );
        assert!(s.cell(CellRef::parse("A2").unwrap()).is_none());
        assert_eq!(
            s.cell(CellRef::parse("A8").unwrap())
                .unwrap()
                .formula
                .as_deref(),
            Some("SUM(A1:A7)")
        );
        assert_eq!(s.merges[0].to_string(), "B4:C5");
        assert_eq!(book.names[0].formula, "表!$A$8");
        assert_eq!(s.row_sizes.size(6), 40.0);
        assert_eq!(
            book.sheets[1]
                .cell(CellRef::new(0, 0))
                .unwrap()
                .formula
                .as_deref(),
            Some("表!A7*2")
        );
        // Deleting what was inserted brings it all back.
        book.restructure(
            0,
            &Lines {
                columns: false,
                at: 1,
                count: 2,
                insert: false,
            },
        );
        let s = &book.sheets[0];
        assert_eq!(
            s.cell(CellRef::parse("A6").unwrap())
                .unwrap()
                .formula
                .as_deref(),
            Some("SUM(A1:A5)")
        );
        assert_eq!(s.merges[0].to_string(), "B2:C3");
        // Deleting column A breaks the other sheet's reference.
        book.restructure(
            0,
            &Lines {
                columns: true,
                at: 0,
                count: 1,
                insert: false,
            },
        );
        assert_eq!(book.sheets[0].cell_count(), 0);
        assert_eq!(book.sheets[0].merges[0].to_string(), "A2:B3");
        assert_eq!(
            book.sheets[1]
                .cell(CellRef::new(0, 0))
                .unwrap()
                .formula
                .as_deref(),
            Some("#REF!*2")
        );
    }
}
