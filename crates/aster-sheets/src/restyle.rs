//! Changing how cells look: bold, sizes, alignment, number formats, fills,
//! borders, and merging cells. A changed look becomes a style; one that
//! looks the same is reused, so formatting a thousand cells adds one style.

use std::collections::HashMap;
use std::sync::Arc;

use crate::address::{CellRange, CellRef, MAX_COLUMNS, MAX_ROWS};
use crate::format::Format;
use crate::model::{Cell, Value, Workbook};
use crate::style::{Borders, CellStyle, HAlign, Line, LineStyle, Rgba, Spread, VAlign, VSpread};

/// One change to cell formatting.
#[derive(Clone, Debug, PartialEq)]
pub enum StyleEdit {
    Bold(bool),
    Italic(bool),
    Underline(bool),
    Strike(bool),
    /// Points.
    Size(f32),
    /// `None` is "by value": text left, numbers right.
    Align(Option<HAlign>),
    Wrap(bool),
    /// A number format: its id in the file (a built-in one, or
    /// [`crate::style::UNNUMBERED_FORMAT`] for one saving numbers) and the
    /// format.
    Format(u32, Arc<Format>),
    Fill(Option<Rgba>),
    /// The text colour; `None` is automatic.
    FontColor(Option<Rgba>),
    /// Thin lines on every side of every cell, or none.
    Borders(bool),
    /// The font family; `None` is the workbook's own.
    FontName(Option<Arc<str>>),
    /// Lines on some sides of every cell only (the assistant's outline and
    /// inside borders are made of these on parts of a range).
    Edges(Edges),
    /// Several parts of the look at once, the Format Cells dialog's.
    Patch(Box<Patch>),
    /// Back to the workbook's plain style: what "clear formats" does.
    Reset,
}

/// A line (or none) for some sides of a cell; a side that is `None` stays as
/// it is, `Some(None)` takes its line away.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Edges {
    pub left: Option<Option<Line>>,
    pub right: Option<Option<Line>>,
    pub top: Option<Option<Line>>,
    pub bottom: Option<Option<Line>>,
}

/// Parts of a cell's look to change together; what is `None` stays as it
/// is on each cell. The Format Cells dialog makes one of the parts the
/// person touched.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Patch {
    /// The number format and its id (see [`StyleEdit::Format`]).
    pub format: Option<(u32, Arc<Format>)>,
    /// Horizontal alignment: `Some(None)` is "by value".
    pub align: Option<Option<HAlign>>,
    pub spread: Option<Spread>,
    pub valign: Option<VAlign>,
    pub vspread: Option<VSpread>,
    pub indent: Option<u8>,
    pub wrap: Option<bool>,
    pub shrink: Option<bool>,
    /// Degrees (−90 to 90) and whether the letters are stacked.
    pub rotation: Option<(i16, bool)>,
}

impl Patch {
    /// Whether it changes nothing.
    pub fn is_empty(&self) -> bool {
        *self == Patch::default()
    }

    fn apply(&self, style: &CellStyle) -> CellStyle {
        let mut out = style.clone();
        if let Some((id, format)) = &self.format
            && format.code() != out.format.code()
        {
            out.format = format.clone();
            out.format_id = *id;
        }
        if let Some(align) = self.align {
            out.align = align;
            // A plain side replaces what spread the text before.
            out.spread = Spread::None;
        }
        if let Some(spread) = self.spread {
            out.spread = spread;
        }
        if let Some(valign) = self.valign {
            out.valign = valign;
            out.vspread = VSpread::None;
        }
        if let Some(vspread) = self.vspread {
            out.vspread = vspread;
        }
        if let Some(indent) = self.indent {
            out.indent = indent;
        }
        if let Some(wrap) = self.wrap {
            out.wrap = wrap;
        }
        if let Some(shrink) = self.shrink {
            out.shrink = shrink;
        }
        if let Some((degrees, stacked)) = self.rotation {
            out.rotation = degrees.clamp(-90, 90);
            out.stacked = stacked;
        }
        out
    }
}

impl StyleEdit {
    fn apply(&self, style: &CellStyle) -> CellStyle {
        let mut out = style.clone();
        let font = |f: &mut CellStyle, change: &dyn Fn(&mut crate::style::Font)| {
            let mut font = (*f.font).clone();
            change(&mut font);
            if font != *f.font {
                f.font = Arc::new(font);
                f.font_id = None;
            }
        };
        match self {
            StyleEdit::Bold(on) => font(&mut out, &|f| f.bold = *on),
            StyleEdit::Italic(on) => font(&mut out, &|f| f.italic = *on),
            StyleEdit::Underline(on) => font(&mut out, &|f| f.underline = *on),
            StyleEdit::Strike(on) => font(&mut out, &|f| f.strike = *on),
            StyleEdit::Size(points) => font(&mut out, &|f| f.size = points.clamp(1.0, 409.0)),
            StyleEdit::Align(align) => {
                out.align = *align;
                out.spread = Spread::None;
            }
            StyleEdit::Patch(patch) => out = patch.apply(style),
            StyleEdit::Reset => out = CellStyle::default(),
            StyleEdit::Wrap(on) => out.wrap = *on,
            StyleEdit::Format(id, format) => {
                if format.code() != out.format.code() {
                    out.format = format.clone();
                    out.format_id = *id;
                }
            }
            StyleEdit::FontColor(color) => font(&mut out, &|f| f.color = *color),
            StyleEdit::Fill(fill) => {
                if *fill != out.fill {
                    out.fill = *fill;
                    out.fill_id = None;
                }
            }
            StyleEdit::FontName(name) => font(&mut out, &|f| f.name.clone_from(name)),
            StyleEdit::Edges(edges) => {
                let mut borders = (*out.borders).clone();
                if let Some(line) = edges.left {
                    borders.left = line;
                }
                if let Some(line) = edges.right {
                    borders.right = line;
                }
                if let Some(line) = edges.top {
                    borders.top = line;
                }
                if let Some(line) = edges.bottom {
                    borders.bottom = line;
                }
                if borders != *out.borders {
                    out.borders = Arc::new(borders);
                    out.border_id = None;
                }
            }
            StyleEdit::Borders(on) => {
                let line = on.then_some(Line {
                    style: LineStyle::Thin,
                    color: None,
                });
                let borders = Borders {
                    left: line,
                    right: line,
                    top: line,
                    bottom: line,
                };
                if borders != *out.borders {
                    out.borders = Arc::new(borders);
                    out.border_id = None;
                }
            }
        }
        out
    }
}

/// Ranges larger than this are formatted only where there are cells, as
/// formatting every cell of a whole column would make a million.
const MAX_FORMATTED: u64 = 200_000;

impl Workbook {
    /// The index of a style that looks like `style`, added if there is none.
    pub fn style_index(&mut self, style: CellStyle) -> u32 {
        if let Some(found) = self.styles.iter().position(|s| s.looks_like(&style)) {
            return found as u32;
        }
        // The default style that is not in the list yet.
        if self.styles.is_empty() && style.looks_like(&CellStyle::default()) {
            return 0;
        }
        self.styles.push(style);
        (self.styles.len() - 1) as u32
    }

    /// The cells to put to apply `edit` to `range` on `sheet`. Empty places
    /// get a cell holding only the new style; cells that would not change
    /// are left out.
    pub fn restyle(
        &mut self,
        sheet: usize,
        range: CellRange,
        edit: &StyleEdit,
    ) -> Vec<(CellRef, Option<Cell>)> {
        let Some(source) = self.sheets.get(sheet) else {
            return Vec::new();
        };
        let count = u64::from(range.rows()) * u64::from(range.cols());
        let places: Vec<(CellRef, Option<Cell>)> = if count <= MAX_FORMATTED {
            let mut out = Vec::with_capacity(count as usize);
            for row in range.first.row..=range.last.row {
                for col in range.first.col..=range.last.col {
                    let at = CellRef::new(row, col);
                    out.push((at, source.cell(at).cloned()));
                }
            }
            out
        } else {
            source
                .cells_in(range)
                .map(|(at, cell)| (at, Some(cell.clone())))
                .collect()
        };
        self.restyle_places(sheet, places, edit, &mut HashMap::new())
    }

    /// The style `old` becomes under `edit`: itself when the edit changes
    /// nothing, else one that looks like the result. `made` remembers.
    fn restyled(&mut self, old: u32, edit: &StyleEdit, made: &mut HashMap<u32, u32>) -> u32 {
        if let Some(&new) = made.get(&old) {
            return new;
        }
        // Plain is the workbook's first style, the file's "Normal".
        if matches!(edit, StyleEdit::Reset) {
            made.insert(old, 0);
            return 0;
        }
        let edited = edit.apply(&self.style(old));
        let new = if edited.looks_like(&self.style(old)) {
            old
        } else {
            self.style_index(edited)
        };
        made.insert(old, new);
        new
    }

    fn restyle_places(
        &mut self,
        sheet: usize,
        places: Vec<(CellRef, Option<Cell>)>,
        edit: &StyleEdit,
        made: &mut HashMap<u32, u32>,
    ) -> Vec<(CellRef, Option<Cell>)> {
        let Some(source) = self.sheets.get(sheet) else {
            return Vec::new();
        };
        let styles_of: Vec<u32> = places
            .iter()
            .map(|(at, cell)| {
                cell.as_ref()
                    .map_or_else(|| source.style_at(*at), |c| c.style)
            })
            .collect();
        let mut out = Vec::new();
        for ((at, cell), old) in places.into_iter().zip(styles_of) {
            let new = self.restyled(old, edit, made);
            let current = cell.as_ref().map_or(0, |c| c.style);
            if (cell.is_some() && new == current) || (cell.is_none() && new == old) {
                continue;
            }
            let mut cell = cell.unwrap_or_else(|| Cell::new(at.col, Value::Empty));
            cell.style = new;
            out.push((at, (!(cell.is_blank() && new == 0)).then_some(cell)));
        }
        out
    }

    /// Apply `edit` to whole lines: whole columns when `range` spans every
    /// row (the whole sheet too), whole rows otherwise. Each line's own
    /// format changes, as Excel keeps it, and so do the cells already in
    /// it; empty places follow the line. Returns the lines' changes (made
    /// already) and the cells to put.
    pub fn restyle_lines(
        &mut self,
        sheet: usize,
        range: CellRange,
        edit: &StyleEdit,
    ) -> (Vec<LineFormat>, Vec<(CellRef, Option<Cell>)>) {
        let Some(source) = self.sheets.get(sheet) else {
            return (Vec::new(), Vec::new());
        };
        let columns = range.rows() == MAX_ROWS;
        let (first, last) = if columns {
            (range.first.col, range.last.col)
        } else {
            (range.first.row, range.last.row)
        };
        let places: Vec<(CellRef, Option<Cell>)> = source
            .cells_in(range)
            .map(|(at, cell)| (at, Some(cell.clone())))
            .collect();
        let mut made = HashMap::new();
        let cells = self.restyle_places(sheet, places, edit, &mut made);
        let mut lines = Vec::new();
        for line in first..=last {
            let target = &self.sheets[sheet];
            let before = if columns {
                target.column_style(line)
            } else {
                target.row_style(line)
            };
            let new = self.restyled(before.unwrap_or(0), edit, &mut made);
            let after = if matches!(edit, StyleEdit::Reset) {
                None
            } else {
                (before.is_some() || new != 0).then_some(new)
            };
            if after == before {
                continue;
            }
            let target = &mut self.sheets[sheet];
            if columns {
                target.set_column_style(line, after);
            } else {
                target.set_row_style(line, after);
            }
            lines.push(LineFormat {
                columns,
                line,
                before,
                after,
            });
        }
        (lines, cells)
    }

    /// Put a whole line's format as it was or will be (undo, redo).
    pub fn set_line_style(&mut self, sheet: usize, columns: bool, line: u32, style: Option<u32>) {
        if let Some(target) = self.sheets.get_mut(sheet) {
            if columns {
                target.set_column_style(line, style);
            } else {
                target.set_row_style(line, style);
            }
        }
    }
}

/// A whole row's or column's format changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineFormat {
    pub columns: bool,
    pub line: u32,
    pub before: Option<u32>,
    pub after: Option<u32>,
}

/// Excel's fill button colour.
pub const YELLOW: Rgba = [0xFF, 0xFF, 0x00, 0xFF];

/// Whether `range` is a whole sheet, row or column.
pub fn is_whole(range: &CellRange) -> bool {
    range.rows() == MAX_ROWS || range.cols() == MAX_COLUMNS
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{SheetBuilder, SheetKind};

    fn at(text: &str) -> CellRef {
        CellRef::parse(text).unwrap()
    }

    fn book() -> Workbook {
        let mut sheet = SheetBuilder::new("表", SheetKind::Worksheet);
        sheet.push(0, Cell::new(0, Value::Text("見出し".into())));
        sheet.push(1, Cell::new(0, Value::Number(1.0)));
        let styles = vec![CellStyle {
            xf: Some(0),
            font_id: Some(0),
            fill_id: Some(0),
            border_id: Some(0),
            ..CellStyle::default()
        }];
        Workbook {
            sheets: vec![sheet.finish()],
            styles,
            ..Workbook::default()
        }
    }

    #[test]
    fn bold_on_a_range_adds_one_style_and_fills_empty_places() {
        let mut book = book();
        let cells = book.restyle(
            0,
            CellRange::parse("A1:B2").unwrap(),
            &StyleEdit::Bold(true),
        );
        assert_eq!(cells.len(), 4);
        assert_eq!(book.styles.len(), 2);
        let bold = &book.styles[1];
        assert!(bold.font.bold);
        assert_eq!(
            (bold.xf, bold.font_id, bold.fill_id),
            (Some(0), None, Some(0))
        );
        assert!(cells.iter().all(|(_, c)| c.as_ref().unwrap().style == 1));
        // The text keeps its value; the empty places are blank cells.
        assert_eq!(
            cells[0].1.as_ref().unwrap().value,
            Value::Text("見出し".into())
        );
        assert!(cells[1].1.as_ref().unwrap().is_blank());
        book.set_cells(0, cells);
        // Again: nothing to change.
        assert!(
            book.restyle(
                0,
                CellRange::parse("A1:B2").unwrap(),
                &StyleEdit::Bold(true)
            )
            .is_empty()
        );
        // Back to plain: the original style is found, and blank cells go.
        let plain = book.restyle(
            0,
            CellRange::parse("A1:B2").unwrap(),
            &StyleEdit::Bold(false),
        );
        assert_eq!(book.styles.len(), 2);
        assert!(plain.iter().filter(|(_, c)| c.is_none()).count() == 2);
    }

    #[test]
    fn each_edit_changes_its_part() {
        let base = CellStyle::default();
        let sized = StyleEdit::Size(14.0).apply(&base);
        assert_eq!(sized.font.size, 14.0);
        let filled = StyleEdit::Fill(Some(YELLOW)).apply(&base);
        assert_eq!((filled.fill, filled.fill_id), (Some(YELLOW), None));
        let boxed = StyleEdit::Borders(true).apply(&base);
        assert!(boxed.borders.left.is_some() && boxed.borders.bottom.is_some());
        assert!(StyleEdit::Borders(false).apply(&boxed).borders.is_empty());
        let percent = StyleEdit::Format(10, Arc::new(Format::builtin(10))).apply(&base);
        assert_eq!(
            (percent.format_id, percent.format.number(0.125, false)),
            (10, "12.50%".into())
        );
        let centred = StyleEdit::Align(Some(HAlign::Center)).apply(&base);
        assert_eq!(centred.align, Some(HAlign::Center));
        assert!(StyleEdit::Wrap(true).apply(&base).wrap);
    }

    #[test]
    fn whole_columns_format_only_their_cells() {
        let mut book = book();
        let column = CellRange::new(CellRef::new(0, 0), CellRef::new(MAX_ROWS - 1, 0));
        assert!(is_whole(&column));
        let cells = book.restyle(0, column, &StyleEdit::Italic(true));
        assert_eq!(cells.len(), 2);
        assert_eq!(cells[1].0, at("A2"));
    }

    fn only_left(style: &CellStyle) -> CellStyle {
        StyleEdit::Align(Some(HAlign::Left)).apply(style)
    }

    #[test]
    fn a_patch_changes_only_what_it_holds() {
        let mut book = book();
        let plain = CellStyle {
            xf: Some(0),
            font_id: Some(0),
            fill_id: Some(0),
            border_id: Some(0),
            ..CellStyle::default()
        };
        let bold = StyleEdit::Bold(true).apply(&plain);
        let cells = book.restyle(0, CellRange::parse("A1").unwrap(), &StyleEdit::Bold(true));
        book.set_cells(0, cells);
        let patch = Patch {
            align: Some(Some(HAlign::Right)),
            indent: Some(2),
            rotation: Some((-45, false)),
            shrink: Some(true),
            ..Patch::default()
        };
        let edit = StyleEdit::Patch(Box::new(patch));
        let cells = book.restyle(0, CellRange::parse("A1:A2").unwrap(), &edit);
        assert_eq!(cells.len(), 2);
        let first = book.styles[cells[0].1.as_ref().unwrap().style as usize].clone();
        assert!(first.font.bold && first.shrink);
        assert_eq!(
            (first.align, first.indent, first.rotation),
            (Some(HAlign::Right), 2, -45)
        );
        // The second cell was plain: the same patch, no bold.
        let second = book.styles[cells[1].1.as_ref().unwrap().style as usize].clone();
        assert!(!second.font.bold && second.shrink);
        let _ = bold;
        // A plain side takes the spreading away; the empty patch is nothing.
        let spread = StyleEdit::Patch(Box::new(Patch {
            spread: Some(Spread::CenterContinuous),
            align: Some(Some(HAlign::Center)),
            ..Patch::default()
        }));
        // Both: the spreading wins, on its plain side.
        let after = spread.apply(&only_left(&plain));
        assert_eq!(
            (after.align, after.spread),
            (Some(HAlign::Center), Spread::CenterContinuous)
        );
        let only_spread = StyleEdit::Patch(Box::new(Patch {
            spread: Some(Spread::Fill),
            ..Patch::default()
        }))
        .apply(&plain);
        assert_eq!(only_spread.spread, Spread::Fill);
        assert_eq!(
            StyleEdit::Align(Some(HAlign::Left))
                .apply(&only_spread)
                .spread,
            Spread::None
        );
        assert!(Patch::default().is_empty());
        let none = book.restyle(
            0,
            CellRange::parse("A1:A2").unwrap(),
            &StyleEdit::Patch(Box::default()),
        );
        assert!(none.is_empty());
    }

    #[test]
    fn reset_goes_back_to_the_first_style_and_takes_line_formats_off() {
        let mut book = book();
        let cells = book.restyle(
            0,
            CellRange::parse("A1:B2").unwrap(),
            &StyleEdit::Bold(true),
        );
        book.set_cells(0, cells);
        let reset = book.restyle(0, CellRange::parse("A1:B2").unwrap(), &StyleEdit::Reset);
        // The empty places go; the cells with values are back to style 0.
        assert_eq!(reset.iter().filter(|(_, c)| c.is_none()).count(), 2);
        assert!(
            reset
                .iter()
                .filter_map(|(_, c)| c.as_ref())
                .all(|c| c.style == 0)
        );
        let column = CellRange::new(CellRef::new(0, 0), CellRef::new(MAX_ROWS - 1, 0));
        let (lines, _) = book.restyle_lines(0, column, &StyleEdit::Italic(true));
        assert_eq!(lines.len(), 1);
        assert!(book.sheets[0].column_style(0).is_some());
        let (lines, _) = book.restyle_lines(0, column, &StyleEdit::Reset);
        assert_eq!(
            (lines[0].after, book.sheets[0].column_style(0)),
            (None, None)
        );
    }
}
