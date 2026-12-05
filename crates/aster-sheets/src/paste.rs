//! Paste special: what of the copied cells goes where, as Excel's "Paste
//! Special" dialog says, and the format painter, which is a paste of
//! formats only.
//!
//! What a copy keeps is in [`crate::clipboard::Clip`]: the cells (values,
//! formulas, formats), notes, list rules, links, merged areas and column
//! widths. [`Workbook::paste_special`] works out what pasting some of
//! them at a selection changes and hands it back as a [`Pasted`]; the
//! caller puts it in place as one undo step.
//!
//! Where the selection is a whole number of times as large as the copied
//! block, the block is repeated to fill it (a single cell fills any
//! selection); otherwise it goes once, at the selection's top left.
//!
//! The choices of "Operation" combine the copied numbers with the numbers
//! already there: a formula is wrapped (`(A1+B1)+5`), an empty cell counts
//! as 0, text and errors in the target stay as they are, a copied empty
//! cell counts as 0 (unless "Skip blanks" is on) and copied text makes a
//! number `#VALUE!`. Transposed formulas move as each cell would if it were
//! copied alone to its new place.

use std::sync::Arc;

use crate::address::{CellRange, CellRef, MAX_COLUMNS, MAX_ROWS};
use crate::clipboard::Clip;
use crate::comment::Comment;
use crate::formula::shift;
use crate::link::Hyperlink;
use crate::model::{Cell, Value, Workbook};
use crate::validation::Validation;

/// What of the copied cells is pasted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PasteWhat {
    /// Everything: formulas, values, formats, notes, rules, links, merges.
    #[default]
    All,
    Formulas,
    Values,
    Formats,
    Comments,
    Validation,
    ColumnWidths,
    FormulasAndNumberFormats,
    ValuesAndNumberFormats,
    /// Everything but the borders: the target keeps its own.
    AllExceptBorders,
}

impl PasteWhat {
    /// The choices in the order the dialog lists them.
    pub const ALL: [PasteWhat; 10] = [
        PasteWhat::All,
        PasteWhat::Formulas,
        PasteWhat::Values,
        PasteWhat::Formats,
        PasteWhat::Comments,
        PasteWhat::Validation,
        PasteWhat::ColumnWidths,
        PasteWhat::FormulasAndNumberFormats,
        PasteWhat::ValuesAndNumberFormats,
        PasteWhat::AllExceptBorders,
    ];

    /// Whether the copied values (or formulas) are pasted.
    pub fn has_content(self) -> bool {
        !matches!(
            self,
            PasteWhat::Formats
                | PasteWhat::Comments
                | PasteWhat::Validation
                | PasteWhat::ColumnWidths
        )
    }

    fn has_comments(self) -> bool {
        matches!(
            self,
            PasteWhat::All | PasteWhat::Comments | PasteWhat::AllExceptBorders
        )
    }

    fn has_rules(self) -> bool {
        matches!(
            self,
            PasteWhat::All | PasteWhat::Validation | PasteWhat::AllExceptBorders
        )
    }

    fn has_links(self) -> bool {
        matches!(self, PasteWhat::All | PasteWhat::AllExceptBorders)
    }

    fn has_merges(self) -> bool {
        matches!(
            self,
            PasteWhat::All | PasteWhat::Formats | PasteWhat::AllExceptBorders
        )
    }
}

/// How the copied numbers meet the numbers in the target.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Operation {
    #[default]
    None,
    Add,
    Subtract,
    Multiply,
    Divide,
}

impl Operation {
    fn symbol(self) -> &'static str {
        match self {
            Operation::None => "",
            Operation::Add => "+",
            Operation::Subtract => "-",
            Operation::Multiply => "*",
            Operation::Divide => "/",
        }
    }

    fn apply(self, target: f64, copied: f64) -> Value {
        let n = match self {
            Operation::None => copied,
            Operation::Add => target + copied,
            Operation::Subtract => target - copied,
            Operation::Multiply => target * copied,
            Operation::Divide => {
                if copied == 0.0 {
                    return Value::Error(Arc::from("#DIV/0!"));
                }
                target / copied
            }
        };
        if n.is_finite() {
            Value::Number(n)
        } else {
            Value::Error(Arc::from("#NUM!"))
        }
    }
}

/// The dialog's choices.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct PasteOptions {
    pub what: PasteWhat,
    pub operation: Operation,
    /// Copied empty cells leave the target as it is.
    pub skip_blanks: bool,
    /// Rows become columns and columns rows.
    pub transpose: bool,
}

impl PasteOptions {
    /// Formats only: what the format painter pastes.
    pub fn formats() -> Self {
        Self {
            what: PasteWhat::Formats,
            ..Self::default()
        }
    }

    /// The choices that make sense together: an operation only goes with
    /// content.
    pub fn normalized(mut self) -> Self {
        if !self.what.has_content() {
            self.operation = Operation::None;
        }
        self
    }
}

/// Why a paste cannot be done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PasteRefusal {
    /// Part of a merged area would be pasted over.
    Merged,
    /// Nothing was copied.
    Nothing,
}

/// What a paste changes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pasted {
    /// The area pasted into, to select.
    pub range: Option<CellRange>,
    pub cells: Vec<(CellRef, Option<Cell>)>,
    /// The notes that change: the cell and its note after (`None` takes it
    /// away).
    pub comments: Vec<(CellRef, Option<Comment>)>,
    /// The sheet's list rules after, when they change.
    pub rules: Option<Vec<Validation>>,
    /// The sheet's links after, when they change.
    pub links: Option<Vec<Hyperlink>>,
    /// The sheet's merged areas after, when they change.
    pub merges: Option<Vec<CellRange>>,
    /// Column widths to set: the column and its width.
    pub widths: Vec<(u32, f64)>,
}

/// The cells two ranges share.
pub fn intersect(a: &CellRange, b: &CellRange) -> Option<CellRange> {
    a.intersects(b).then(|| CellRange {
        first: CellRef::new(a.first.row.max(b.first.row), a.first.col.max(b.first.col)),
        last: CellRef::new(a.last.row.min(b.last.row), a.last.col.min(b.last.col)),
    })
}

/// `range` without the cells of `hole`: up to four ranges.
pub fn subtract(range: CellRange, hole: CellRange) -> Vec<CellRange> {
    let Some(cut) = intersect(&range, &hole) else {
        return vec![range];
    };
    let mut out = Vec::with_capacity(4);
    if range.first.row < cut.first.row {
        out.push(CellRange::new(
            range.first,
            CellRef::new(cut.first.row - 1, range.last.col),
        ));
    }
    if cut.last.row < range.last.row {
        out.push(CellRange::new(
            CellRef::new(cut.last.row + 1, range.first.col),
            range.last,
        ));
    }
    if range.first.col < cut.first.col {
        out.push(CellRange::new(
            CellRef::new(cut.first.row, range.first.col),
            CellRef::new(cut.last.row, cut.first.col - 1),
        ));
    }
    if cut.last.col < range.last.col {
        out.push(CellRange::new(
            CellRef::new(cut.first.row, cut.last.col + 1),
            CellRef::new(cut.last.row, range.last.col),
        ));
    }
    out
}

/// More cells than this are not repeated to fill a selection.
const MAX_TILED: u64 = 1_000_000;

impl Workbook {
    /// A style like `base` with the number format of `from`.
    fn style_with_format_of(&mut self, base: u32, from: u32) -> u32 {
        let (a, b) = (self.style(base), self.style(from));
        if a.format.code() == b.format.code() {
            return base;
        }
        let mut made = a;
        made.format = b.format;
        made.format_id = b.format_id;
        self.style_index(made)
    }

    /// A style like `base` with the borders of `from`.
    fn style_with_borders_of(&mut self, base: u32, from: u32) -> u32 {
        let (a, b) = (self.style(base), self.style(from));
        if a.borders == b.borders {
            return base;
        }
        let mut made = a;
        made.borders = b.borders;
        made.border_id = b.border_id;
        self.style_index(made)
    }

    /// What pasting `clip` at `selection` on `sheet` with `options` would
    /// change. Formats the paste makes new are added to the workbook (the
    /// caller drops them if it puts nothing); nothing else is changed.
    pub fn paste_special(
        &mut self,
        clip: &Clip,
        sheet: usize,
        selection: CellRange,
        options: &PasteOptions,
    ) -> Result<Pasted, PasteRefusal> {
        let options = options.normalized();
        if self.sheets.get(sheet).is_none() || clip.range.rows() == 0 {
            return Err(PasteRefusal::Nothing);
        }
        let what = options.what;
        let (rows, cols) = (clip.range.rows(), clip.range.cols());
        let (h, w) = if options.transpose {
            (cols, rows)
        } else {
            (rows, cols)
        };
        // Repeat the block to fill a selection that holds it whole times.
        let fits = |have: u32, size: u32| have >= size && have.is_multiple_of(size);
        let (mut across, mut down) = (1u32, 1u32);
        if fits(selection.rows(), h) && fits(selection.cols(), w) {
            down = selection.rows() / h;
            across = selection.cols() / w;
        }
        if u64::from(down) * u64::from(across) * u64::from(h) * u64::from(w) > MAX_TILED {
            (across, down) = (1, 1);
        }
        let origin = selection.first;
        let end = CellRef::new(
            (origin.row.saturating_add(down * h)).min(MAX_ROWS) - 1,
            (origin.col.saturating_add(across * w)).min(MAX_COLUMNS) - 1,
        );
        let area = CellRange::new(origin, end);

        if what.has_merges()
            && self.sheets[sheet]
                .merges
                .iter()
                .any(|m| m.intersects(&area) && intersect(m, &area) != Some(*m))
        {
            return Err(PasteRefusal::Merged);
        }

        let mut out = Pasted {
            range: Some(area),
            ..Pasted::default()
        };
        let place = |tile_row: u32, tile_col: u32, r: u32, c: u32| -> CellRef {
            let (dr, dc) = if options.transpose { (c, r) } else { (r, c) };
            CellRef::new(
                origin.row.saturating_add(tile_row * h + dr),
                origin.col.saturating_add(tile_col * w + dc),
            )
        };

        if what.has_content() || what == PasteWhat::Formats {
            for tile_row in 0..down {
                for tile_col in 0..across {
                    for r in 0..rows {
                        for c in 0..cols {
                            let at = place(tile_row, tile_col, r, c);
                            if at.row >= MAX_ROWS || at.col >= MAX_COLUMNS {
                                continue;
                            }
                            let src = clip
                                .cells
                                .binary_search_by_key(&(r, c), |(rel, _)| (rel.row, rel.col))
                                .ok()
                                .map(|i| &clip.cells[i].1);
                            let src_at =
                                CellRef::new(clip.range.first.row + r, clip.range.first.col + c);
                            if let Some(cell) = self.paste_cell(sheet, at, src, src_at, &options) {
                                out.cells.push((at, cell));
                            }
                        }
                    }
                }
            }
        }

        if what.has_comments() {
            let current = &self.sheets[sheet].comments;
            for tile_row in 0..down {
                for tile_col in 0..across {
                    for r in 0..rows {
                        for c in 0..cols {
                            let at = place(tile_row, tile_col, r, c);
                            if at.row >= MAX_ROWS || at.col >= MAX_COLUMNS {
                                continue;
                            }
                            let src = clip
                                .comments
                                .binary_search_by_key(&(r, c), |(rel, _)| (rel.row, rel.col))
                                .ok()
                                .map(|i| &clip.comments[i].1);
                            let now = current.get(&at);
                            if now.is_some_and(|n| n.threaded) || src.is_some_and(|s| s.threaded) {
                                continue;
                            }
                            match (src, now) {
                                (Some(new), now) if now != Some(new) => {
                                    out.comments.push((at, Some(new.clone())));
                                }
                                // Pasting only comments leaves a cell
                                // without one as it is.
                                (None, Some(_)) if what != PasteWhat::Comments => {
                                    out.comments.push((at, None));
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
        }

        let map_range = |tile_row: u32, tile_col: u32, rel: &CellRange| -> Option<CellRange> {
            let a = place(tile_row, tile_col, rel.first.row, rel.first.col);
            let b = place(tile_row, tile_col, rel.last.row, rel.last.col);
            (a.row < MAX_ROWS && a.col < MAX_COLUMNS).then(|| {
                CellRange::new(
                    a,
                    CellRef::new(b.row.min(MAX_ROWS - 1), b.col.min(MAX_COLUMNS - 1)),
                )
            })
        };

        if what.has_rules() {
            let target = &self.sheets[sheet];
            let mut rules: Vec<Validation> = target
                .validations
                .iter()
                .filter_map(|rule| {
                    let mut rule = rule.clone();
                    rule.ranges = rule
                        .ranges
                        .iter()
                        .flat_map(|r| subtract(*r, area))
                        .collect();
                    (!rule.ranges.is_empty()).then_some(rule)
                })
                .collect();
            for rule in &clip.rules {
                let mut moved = rule.clone();
                moved.ranges = Vec::new();
                for tile_row in 0..down {
                    for tile_col in 0..across {
                        moved.ranges.extend(
                            rule.ranges
                                .iter()
                                .filter_map(|r| map_range(tile_row, tile_col, r)),
                        );
                    }
                }
                if !moved.ranges.is_empty() {
                    rules.push(moved);
                }
            }
            if rules != target.validations {
                out.rules = Some(rules);
            }
        }

        if what.has_links() {
            let target = &self.sheets[sheet];
            let mut links: Vec<Hyperlink> = target
                .links()
                .iter()
                .flat_map(|link| {
                    subtract(link.range, area)
                        .into_iter()
                        .map(|range| Hyperlink {
                            range,
                            ..link.clone()
                        })
                })
                .collect();
            for link in &clip.links {
                for tile_row in 0..down {
                    for tile_col in 0..across {
                        if let Some(range) = map_range(tile_row, tile_col, &link.range) {
                            links.push(Hyperlink {
                                range,
                                ..link.clone()
                            });
                        }
                    }
                }
            }
            let mut before = target.links().to_vec();
            let mut after = links.clone();
            let key = |l: &Hyperlink| (l.range.first.row, l.range.first.col, l.range.last.row);
            before.sort_by_key(key);
            after.sort_by_key(key);
            if before != after {
                out.links = Some(links);
            }
        }

        if what.has_merges() {
            let target = &self.sheets[sheet];
            let mut merges: Vec<CellRange> = target
                .merges
                .iter()
                .filter(|m| !m.intersects(&area))
                .copied()
                .collect();
            for merge in &clip.merges {
                for tile_row in 0..down {
                    for tile_col in 0..across {
                        if let Some(range) = map_range(tile_row, tile_col, merge)
                            && range.first != range.last
                        {
                            merges.push(range);
                        }
                    }
                }
            }
            if merges != target.merges {
                out.merges = Some(merges);
            }
        }

        if what == PasteWhat::ColumnWidths && !clip.widths.is_empty() {
            let across = if options.transpose { 1 } else { across };
            let width = clip.range.cols();
            for tile_col in 0..across {
                for (j, size) in clip.widths.iter().enumerate() {
                    let col = origin.col.saturating_add(tile_col * width + j as u32);
                    if col < MAX_COLUMNS && self.sheets[sheet].columns.size(col) != *size {
                        out.widths.push((col, *size));
                    }
                }
            }
        }
        Ok(out)
    }

    /// What one target cell becomes when `src` (copied from `src_at`) is
    /// pasted on it. `None` leaves it as it is; `Some(None)` empties it.
    fn paste_cell(
        &mut self,
        sheet: usize,
        at: CellRef,
        src: Option<&Cell>,
        src_at: CellRef,
        options: &PasteOptions,
    ) -> Option<Option<Cell>> {
        let what = options.what;
        let target = &self.sheets[sheet];
        let dest = target.cell(at).cloned();
        let dest_style = dest
            .as_ref()
            .map_or_else(|| target.style_at(at), |c| c.style);
        let src_style = src.map_or(0, |c| c.style);
        let src_blank = src.is_none_or(Cell::is_blank);
        if options.skip_blanks {
            let skip = if what == PasteWhat::Formats {
                src.is_none()
            } else {
                src_blank
            };
            if skip {
                return None;
            }
        }
        let mut value = dest.as_ref().map_or(Value::Empty, |c| c.value.clone());
        let mut formula = dest.as_ref().and_then(|c| c.formula.clone());
        if what.has_content() {
            let from = src.filter(|c| !c.is_blank());
            let values_only = matches!(what, PasteWhat::Values | PasteWhat::ValuesAndNumberFormats);
            if options.operation == Operation::None {
                value = from.map_or(Value::Empty, |c| c.value.clone());
                formula = if values_only {
                    None
                } else {
                    from.and_then(|c| c.formula.as_ref()).map(|f| {
                        Arc::from(shift(
                            f,
                            i64::from(at.row) - i64::from(src_at.row),
                            i64::from(at.col) - i64::from(src_at.col),
                        ))
                    })
                };
            } else {
                let copied = match from.map(|c| &c.value) {
                    None | Some(Value::Empty) => Ok(0.0),
                    Some(Value::Number(n)) => Ok(*n),
                    Some(Value::Bool(b)) => Ok(f64::from(u8::from(*b))),
                    Some(Value::Error(e)) => Err(Value::Error(e.clone())),
                    Some(Value::Text(_)) => Err(Value::Error(Arc::from("#VALUE!"))),
                };
                match (&value, &formula) {
                    (_, Some(f)) => {
                        // A formula is wrapped and keeps its result until
                        // it is calculated again.
                        if let Ok(n) = copied {
                            let number = crate::format::general(n);
                            formula = Some(Arc::from(format!(
                                "({f}){}{number}",
                                options.operation.symbol()
                            )));
                            if let Value::Number(d) = value {
                                value = options.operation.apply(d, n);
                            }
                        } else if let Err(error) = copied {
                            value = error;
                            formula = None;
                        }
                    }
                    (Value::Number(_) | Value::Empty, None) => {
                        let d = match value {
                            Value::Number(d) => d,
                            _ => 0.0,
                        };
                        value = match copied {
                            Ok(n) => options.operation.apply(d, n),
                            Err(error) => error,
                        };
                    }
                    // Text, truth values and errors stay.
                    _ => {}
                }
            }
        }
        let style = match what {
            PasteWhat::All | PasteWhat::Formats => src_style,
            PasteWhat::AllExceptBorders => self.style_with_borders_of(src_style, dest_style),
            PasteWhat::FormulasAndNumberFormats | PasteWhat::ValuesAndNumberFormats => {
                self.style_with_format_of(dest_style, src_style)
            }
            _ => dest_style,
        };
        let cell = Cell {
            col: at.col,
            value,
            style,
            formula,
        };
        Some((!(cell.is_blank() && cell.style == 0)).then_some(cell))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{SheetBuilder, SheetKind};
    use crate::style::CellStyle;

    fn at(text: &str) -> CellRef {
        CellRef::parse(text).unwrap()
    }

    fn range(text: &str) -> CellRange {
        CellRange::parse(text).unwrap()
    }

    fn number(col: u32, n: f64, style: u32) -> Cell {
        let mut cell = Cell::new(col, Value::Number(n));
        cell.style = style;
        cell
    }

    /// Styles: 0 plain, 1 "0.00", 2 with a thin border all round.
    fn styles() -> Vec<CellStyle> {
        let bordered = CellStyle {
            borders: Arc::new(crate::style::Borders {
                left: Some(crate::style::Line {
                    style: crate::style::LineStyle::Thin,
                    color: None,
                }),
                ..crate::style::Borders::default()
            }),
            ..CellStyle::default()
        };
        vec![
            CellStyle::default(),
            CellStyle {
                format: Arc::new(crate::format::Format::parse("0.00")),
                format_id: 2,
                ..CellStyle::default()
            },
            bordered,
        ]
    }

    /// A1 10 (fmt 0.00), B1 =A1*2, C1 "text", A2 empty styled 2, D1 3,
    /// F1 5, F2 7 and G2 "x" for the targets.
    fn book() -> Workbook {
        let mut sheet = SheetBuilder::new("表", SheetKind::Worksheet);
        sheet.push(0, number(0, 10.0, 1));
        let mut f = number(1, 20.0, 0);
        f.formula = Some(Arc::from("A1*2"));
        sheet.push(0, f);
        sheet.push(0, Cell::new(2, Value::Text(Arc::from("text"))));
        sheet.push(0, number(3, 3.0, 0));
        let mut styled = Cell::new(0, Value::Empty);
        styled.style = 2;
        sheet.push(1, styled);
        sheet.push(5, number(5, 5.0, 2));
        sheet.push(6, number(5, 7.0, 0));
        sheet.push(6, Cell::new(6, Value::Text(Arc::from("x"))));
        sheet.comments.insert(at("A1"), Comment::note("me", "ten"));
        sheet.validations.push(Validation {
            ranges: vec![range("A1")],
            source: crate::validation::ListSource::Items(vec!["a".into(), "b".into()]),
            allow_blank: true,
            show_arrow: true,
            show_error: true,
            style: crate::validation::ErrorStyle::Stop,
            error_title: String::new(),
            error: String::new(),
            allow: crate::validation::Allow::List,
            ..Default::default()
        });
        sheet
            .hyperlinks
            .push(Hyperlink::to_address(at("C1"), "https://a.example"));
        sheet.merge(range("D2:E2"));
        Workbook {
            sheets: vec![sheet.finish()],
            styles: styles(),
            ..Workbook::default()
        }
    }

    fn paste(book: &mut Workbook, from: &str, to: &str, options: PasteOptions) -> Pasted {
        let clip = book.copy(0, range(from), false).unwrap();
        book.paste_special(&clip, 0, range(to), &options).unwrap()
    }

    fn cell_of<'a>(p: &'a Pasted, place: &str) -> Option<&'a Cell> {
        p.cells.iter().find(|(a, _)| *a == at(place))?.1.as_ref()
    }

    fn with(what: PasteWhat) -> PasteOptions {
        PasteOptions {
            what,
            ..PasteOptions::default()
        }
    }

    #[test]
    fn all_brings_everything() {
        let mut b = book();
        let p = paste(&mut b, "A1:C1", "A8", with(PasteWhat::All));
        let a = cell_of(&p, "A8").unwrap();
        assert_eq!((a.value.clone(), a.style), (Value::Number(10.0), 1));
        // The formula moved with its cell.
        assert_eq!(cell_of(&p, "B8").unwrap().formula.as_deref(), Some("A8*2"));
        assert_eq!(p.comments.len(), 1);
        assert_eq!(p.comments[0].0, at("A8"));
        assert_eq!(p.rules.as_ref().unwrap().len(), 2);
        assert_eq!(p.links.as_ref().unwrap().len(), 2);
        assert_eq!(p.range, Some(range("A8:C8")));
    }

    #[test]
    fn formulas_values_and_formats_are_separate() {
        let mut b = book();
        let p = paste(&mut b, "A1:B1", "F7:G7", with(PasteWhat::Formulas));
        // F7 keeps its own style (0), takes the value, formula follows.
        let f = cell_of(&p, "G7").unwrap();
        assert_eq!(f.formula.as_deref(), Some("F7*2"));
        assert_eq!(f.style, 0);
        assert_eq!(cell_of(&p, "F7").unwrap().style, 0);
        assert!(p.comments.is_empty() && p.rules.is_none());

        let p = paste(&mut b, "A1:B1", "F7:G7", with(PasteWhat::Values));
        let g = cell_of(&p, "G7").unwrap();
        assert_eq!(
            (g.value.clone(), g.formula.clone()),
            (Value::Number(20.0), None)
        );

        let p = paste(&mut b, "A1:B1", "F6:G6", with(PasteWhat::Formats));
        // The value of F6 stays, its format becomes the copied one.
        let f6 = cell_of(&p, "F6").unwrap();
        assert_eq!((f6.value.clone(), f6.style), (Value::Number(5.0), 1));
        assert!(
            p.cells
                .iter()
                .all(|(_, c)| c.as_ref().is_none_or(|c| c.formula.is_none()))
        );
    }

    #[test]
    fn number_formats_and_borders_are_mixed_with_the_targets() {
        let mut b = book();
        // F6 has a border (style 2); take A1's number format and value.
        let p = paste(&mut b, "A1", "F6", with(PasteWhat::ValuesAndNumberFormats));
        let cell = cell_of(&p, "F6").unwrap();
        let style = b.style(cell.style);
        assert_eq!(style.format.code(), "0.00");
        assert!(style.borders.left.is_some());
        assert_eq!(cell.value, Value::Number(10.0));
        // All except borders: A1's look, F6's border.
        let p = paste(&mut b, "A1", "F6", with(PasteWhat::AllExceptBorders));
        let cell = cell_of(&p, "F6").unwrap();
        let style = b.style(cell.style);
        assert_eq!(style.format.code(), "0.00");
        assert!(style.borders.left.is_some());
        // A1's own had none.
        let p2 = paste(&mut b, "A1", "G7", with(PasteWhat::AllExceptBorders));
        assert!(
            b.style(cell_of(&p2, "G7").unwrap().style)
                .borders
                .left
                .is_none()
        );
    }

    #[test]
    fn comments_rules_widths_and_merges() {
        let mut b = book();
        let p = paste(&mut b, "A1", "F7", with(PasteWhat::Comments));
        assert!(p.cells.is_empty());
        assert_eq!(
            p.comments,
            vec![(at("F7"), Some(Comment::note("me", "ten")))]
        );
        // Comments only does not erase a note the source lacks.
        let p = paste(&mut b, "A2", "A1", with(PasteWhat::Comments));
        assert!(p.comments.is_empty());
        let p = paste(&mut b, "A2", "A1", with(PasteWhat::All));
        assert_eq!(p.comments, vec![(at("A1"), None)]);

        let p = paste(&mut b, "A1", "F7:F8", with(PasteWhat::Validation));
        assert!(p.cells.is_empty());
        // One copy per cell of the selection.
        assert_eq!(
            p.rules.as_ref().unwrap()[1].ranges,
            vec![range("F7"), range("F8")]
        );
        // Pasting nothing over a rule takes the rule off.
        let p = paste(&mut b, "A2", "A1", with(PasteWhat::Validation));
        assert!(p.rules.as_ref().unwrap().is_empty());

        b.sheets[0].columns.set(0, 1, 120.0);
        let p = paste(&mut b, "A1", "H1", with(PasteWhat::ColumnWidths));
        assert_eq!(p.widths, vec![(7, 120.0)]);

        let p = paste(&mut b, "D2:E2", "A9", with(PasteWhat::Formats));
        assert!(p.merges.as_ref().unwrap().contains(&range("A9:B9")));
        // Pasting a merge over part of another is refused.
        let clip = b.copy(0, range("D2:E2"), false).unwrap();
        assert_eq!(
            b.paste_special(&clip, 0, range("E2"), &with(PasteWhat::All)),
            Err(PasteRefusal::Merged)
        );
    }

    #[test]
    fn operations_on_numbers_blanks_and_text() {
        let mut b = book();
        let op = |operation| PasteOptions {
            what: PasteWhat::Values,
            operation,
            ..PasteOptions::default()
        };
        // D1 (3) over A1 (10)... copy D1, paste over F6:F7 (5 and 7).
        let p = paste(&mut b, "D1", "F6:F7", op(Operation::Add));
        assert_eq!(cell_of(&p, "F6").unwrap().value, Value::Number(8.0));
        assert_eq!(cell_of(&p, "F7").unwrap().value, Value::Number(10.0));
        let p = paste(&mut b, "D1", "F6:F7", op(Operation::Subtract));
        assert_eq!(cell_of(&p, "F7").unwrap().value, Value::Number(4.0));
        let p = paste(&mut b, "D1", "F6:F7", op(Operation::Multiply));
        assert_eq!(cell_of(&p, "F7").unwrap().value, Value::Number(21.0));
        let p = paste(&mut b, "D1", "F6:F7", op(Operation::Divide));
        assert_eq!(cell_of(&p, "F6").unwrap().value, Value::Number(5.0 / 3.0));
        // An empty copied cell counts as 0: multiply gives 0, divide #DIV/0!.
        let p = paste(&mut b, "H3", "F6", op(Operation::Multiply));
        assert_eq!(cell_of(&p, "F6").unwrap().value, Value::Number(0.0));
        let p = paste(&mut b, "H3", "F6", op(Operation::Divide));
        assert_eq!(
            cell_of(&p, "F6").unwrap().value,
            Value::Error(Arc::from("#DIV/0!"))
        );
        // ... unless blanks are skipped.
        let skipping = PasteOptions {
            skip_blanks: true,
            ..op(Operation::Multiply)
        };
        let p = paste(&mut b, "H3", "F6", skipping);
        assert!(p.cells.is_empty());
        // Copied text makes a number #VALUE!; text in the target stays.
        let p = paste(&mut b, "C1", "F6", op(Operation::Add));
        assert_eq!(
            cell_of(&p, "F6").unwrap().value,
            Value::Error(Arc::from("#VALUE!"))
        );
        let p = paste(&mut b, "D1", "G7", op(Operation::Add));
        assert_eq!(
            cell_of(&p, "G7").unwrap().value,
            Value::Text(Arc::from("x"))
        );
        // An empty target counts as 0.
        let p = paste(&mut b, "D1", "H9", op(Operation::Add));
        assert_eq!(cell_of(&p, "H9").unwrap().value, Value::Number(3.0));
        // A formula is wrapped.
        let p = paste(&mut b, "D1", "B1", op(Operation::Add));
        let wrapped = cell_of(&p, "B1").unwrap();
        assert_eq!(wrapped.formula.as_deref(), Some("(A1*2)+3"));
        assert_eq!(wrapped.value, Value::Number(23.0));
        // Operations do not go with formats alone.
        let formats = PasteOptions {
            what: PasteWhat::Formats,
            operation: Operation::Add,
            ..PasteOptions::default()
        };
        assert_eq!(formats.normalized().operation, Operation::None);
    }

    #[test]
    fn skip_blanks_keeps_the_target() {
        let mut b = book();
        let skipping = PasteOptions {
            skip_blanks: true,
            ..PasteOptions::default()
        };
        // A1:D1 over F7:I7 with C1... copy A1:D2: row 2 is empty but A2.
        let p = paste(&mut b, "H1:I1", "F7:G7", skipping);
        assert!(p.cells.is_empty());
        let p = paste(&mut b, "H1:I1", "F7:G7", PasteOptions::default());
        // Without skipping the cells are emptied.
        assert_eq!(p.cells.len(), 2);
        assert!(p.cells.iter().all(|(_, c)| c.is_none()));
    }

    #[test]
    fn transposing_moves_formulas_as_a_copy_would() {
        let mut b = book();
        let options = PasteOptions {
            transpose: true,
            ..PasteOptions::default()
        };
        let p = paste(&mut b, "A1:C1", "A10", options);
        assert_eq!(p.range, Some(range("A10:A12")));
        assert_eq!(cell_of(&p, "A10").unwrap().value, Value::Number(10.0));
        // B1 (=A1*2) goes to A11: nine down and one left of where it was.
        assert_eq!(
            cell_of(&p, "A11").unwrap().formula.as_deref(),
            Some("#REF!*2")
        );
        assert_eq!(
            cell_of(&p, "A12").unwrap().value,
            Value::Text(Arc::from("text"))
        );
        // The link on C1 went to A12.
        assert_eq!(
            p.links.as_ref().unwrap().last().unwrap().range,
            CellRange::single(at("A12"))
        );
        let p = paste(&mut b, "A1:A2", "F10", options);
        assert_eq!(p.range, Some(range("F10:G10")));
    }

    #[test]
    fn a_block_fills_a_selection_that_holds_it_whole_times() {
        let mut b = book();
        let p = paste(&mut b, "A1:B1", "F6:I7", PasteOptions::default());
        assert_eq!(p.range, Some(range("F6:I7")));
        assert_eq!(p.cells.len(), 8);
        assert!(cell_of(&p, "H7").is_some());
        // Three columns do not hold two whole times: pasted once.
        let p = paste(&mut b, "A1:B1", "F6:H6", PasteOptions::default());
        assert_eq!(p.range, Some(range("F6:G6")));
    }

    #[test]
    fn what_is_removed_from_ranges() {
        assert_eq!(
            subtract(range("A1:C3"), range("B2")),
            vec![range("A1:C1"), range("A3:C3"), range("A2"), range("C2")]
        );
        assert_eq!(subtract(range("A1:A2"), range("C1")), vec![range("A1:A2")]);
        assert!(subtract(range("B2"), range("A1:C3")).is_empty());
    }
}
