//! The model as the protocol shows it: cells with what they display,
//! styles, and the shape of a sheet.

use std::collections::BTreeSet;

use aster_sheets::{
    Cell, CellRange, CellRef, CellStyle, HAlign, LineStyle, Rgba, Sheet, SheetKind, VAlign, Value,
    Workbook,
};

use crate::protocol::{
    Align, Border, BorderStyle, Borders, CellKind, CellView, Range, SheetMeta, Style, Styles,
    VAlign as WireVAlign,
};

/// Most entries of `row_heights` and `col_widths` a sheet's meta lists. A
/// file that sizes every one of a million rows would otherwise make a
/// million entries.
const MAX_SIZES: usize = 20_000;

/// `#rrggbb`, lower case, for a colour of the model.
pub fn hex(color: Rgba) -> String {
    format!("#{:02x}{:02x}{:02x}", color[0], color[1], color[2])
}

/// A colour as the protocol writes it: `#rrggbb`, either case.
pub fn parse_hex(text: &str) -> Option<Rgba> {
    let digits = text.strip_prefix('#')?;
    if digits.len() != 6 || !digits.is_ascii() {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&digits[i..i + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?, 0xFF])
}

fn wire_border(line: &aster_sheets::Line) -> Border {
    let style = match line.style {
        LineStyle::Hair | LineStyle::Thin => BorderStyle::Thin,
        LineStyle::Medium => BorderStyle::Medium,
        LineStyle::Thick => BorderStyle::Thick,
        LineStyle::Double => BorderStyle::Double,
        LineStyle::Dotted => BorderStyle::Dotted,
        LineStyle::Dashed | LineStyle::DashDot | LineStyle::DashDotDot => BorderStyle::Dashed,
        LineStyle::MediumDashed
        | LineStyle::MediumDashDot
        | LineStyle::MediumDashDotDot
        | LineStyle::SlantDashDot => BorderStyle::Medium,
    };
    Border {
        style,
        color: hex(line.color.unwrap_or([0, 0, 0, 0xFF])),
    }
}

/// A style of the workbook as the protocol writes it. What the workbook's
/// first style (its "Normal") already has is the default and is left out, so
/// a client that draws its own default looks the same as the file.
pub fn style_json(book: &Workbook, index: u32) -> Style {
    let base = book.styles.first().cloned().unwrap_or_default();
    let style = book.style(index);
    let mut out = Style::default();
    let more = |now: bool, then: bool| (now && !then).then_some(true);
    out.bold = more(style.font.bold, base.font.bold);
    out.italic = more(style.font.italic, base.font.italic);
    out.underline = more(style.font.underline, base.font.underline);
    out.strike = more(style.font.strike, base.font.strike);
    if style.font.color != base.font.color {
        out.color = style.font.color.map(hex);
    }
    out.fill = style.fill.map(hex);
    out.align = style.align.map(|a| match a {
        HAlign::Left => Align::Left,
        HAlign::Center => Align::Center,
        HAlign::Right => Align::Right,
    });
    out.valign = match style.valign {
        VAlign::Top => Some(WireVAlign::Top),
        VAlign::Center => Some(WireVAlign::Middle),
        VAlign::Bottom => None,
    };
    out.wrap = style.wrap.then_some(true);
    if style.font.name != base.font.name {
        out.font = style.font.name.as_ref().map(|n| n.to_string());
    }
    if style.font.size != base.font.size {
        out.font_size = Some(f64::from(style.font.size));
    }
    let code = style.format.code();
    if code != "General" && !code.is_empty() && code != base.format.code() {
        out.number_format = Some(code.to_owned());
    }
    if !style.borders.is_empty() {
        out.border = Some(Borders {
            top: style.borders.top.as_ref().map(wire_border),
            right: style.borders.right.as_ref().map(wire_border),
            bottom: style.borders.bottom.as_ref().map(wire_border),
            left: style.borders.left.as_ref().map(wire_border),
        });
    }
    out
}

/// What a cell shows, for the protocol. Style ids that were used are added
/// to `used`.
pub fn cell_view(book: &Workbook, at: CellRef, cell: &Cell, used: &mut BTreeSet<u32>) -> CellView {
    let mut view = CellView {
        r: at.row,
        c: at.col,
        t: None,
        k: None,
        i: None,
        s: None,
        tc: None,
    };
    if cell.style != 0 {
        view.s = Some(cell.style);
        used.insert(cell.style);
    }
    if let Some(shown) = book.display(cell) {
        // A formula that has no result yet shows nothing, not its own text.
        if shown.kind != aster_sheets::DisplayKind::Uncomputed {
            view.k = match &cell.value {
                Value::Number(_) if book.style(cell.style).format.is_date() => Some(CellKind::Date),
                Value::Number(_) => Some(CellKind::Number),
                Value::Bool(_) => Some(CellKind::Bool),
                Value::Error(_) => Some(CellKind::Error),
                Value::Text(_) | Value::Empty => None,
            };
            view.tc = shown.color.map(hex);
            view.t = Some(shown.text);
        }
        let input = book.input_text(cell);
        if view.t.as_deref() != Some(input.as_str()) && !input.is_empty() {
            view.i = Some(input);
        }
    }
    view
}

/// The view of whatever is at `at` on `sheet`: the cell, or the empty
/// `{r, c}` that tells a client to forget what it had there.
pub fn view_at(book: &Workbook, sheet: &Sheet, at: CellRef, used: &mut BTreeSet<u32>) -> CellView {
    match sheet.cell(at) {
        Some(cell) => cell_view(book, at, cell, used),
        None => CellView {
            r: at.row,
            c: at.col,
            t: None,
            k: None,
            i: None,
            s: None,
            tc: None,
        },
    }
}

/// The styles of `used` as the protocol writes them.
pub fn styles_of(book: &Workbook, used: &BTreeSet<u32>) -> Styles {
    used.iter()
        .map(|&id| (id.to_string(), style_json(book, id)))
        .collect()
}

/// Whether a sheet is one the protocol shows: a visible worksheet.
pub fn is_shown(sheet: &Sheet) -> bool {
    sheet.kind == SheetKind::Worksheet && !sheet.hidden
}

fn sizes(axis: &aster_sheets::Axis) -> Vec<(u32, f64)> {
    let mut out = Vec::new();
    for (first, end, size) in axis.runs() {
        if size == axis.default_size() {
            continue;
        }
        for line in first..end {
            if out.len() >= MAX_SIZES {
                return out;
            }
            out.push((line, size));
        }
    }
    out
}

/// A sheet's shape, for the sheet with the id `id`.
pub fn sheet_meta(sheet: &Sheet, id: u32) -> SheetMeta {
    let (rows, cols) = sheet
        .used_range()
        .map_or((0, 0), |used| (used.last.row + 1, used.last.col + 1));
    SheetMeta {
        id,
        name: sheet.name.clone(),
        rows,
        cols,
        default_row_height: sheet.row_sizes.default_size(),
        default_col_width: sheet.columns.default_size(),
        row_heights: sizes(&sheet.row_sizes),
        col_widths: sizes(&sheet.columns),
        frozen_rows: sheet.frozen.0,
        frozen_cols: sheet.frozen.1,
        merges: sheet.merges.iter().map(|m| wire_range(*m)).collect(),
    }
}

pub fn wire_range(range: CellRange) -> Range {
    Range {
        r0: range.first.row,
        c0: range.first.col,
        r1: range.last.row,
        c1: range.last.col,
    }
}

/// The most cells one `sheet.cells` call answers.
pub const MAX_CELLS_PER_CALL: u64 = 20_000;

/// A range of the protocol cut to what one call answers (whole rows, as
/// many as fit) and kept inside the sheet's limits. `None` for a range that
/// starts outside the sheet or is the wrong way round.
pub fn answerable(range: Range) -> Option<CellRange> {
    if range.r0 > range.r1 || range.c0 > range.c1 {
        return None;
    }
    if range.r0 >= aster_sheets::MAX_ROWS || range.c0 >= aster_sheets::MAX_COLUMNS {
        return None;
    }
    let r1 = range.r1.min(aster_sheets::MAX_ROWS - 1);
    let c1 = range.c1.min(aster_sheets::MAX_COLUMNS - 1);
    let width = u64::from(c1 - range.c0) + 1;
    let rows_that_fit = (MAX_CELLS_PER_CALL / width).max(1);
    let r1 = u64::from(r1).min(u64::from(range.r0) + rows_that_fit - 1) as u32;
    Some(CellRange::new(
        CellRef::new(range.r0, range.c0),
        CellRef::new(r1, c1),
    ))
}

/// The cells of `range` that have content or a style of their own, and the
/// styles they use.
pub fn cells_in(book: &Workbook, sheet: &Sheet, range: CellRange) -> (Vec<CellView>, Styles) {
    let mut used = BTreeSet::new();
    let cells = sheet
        .cells_in(range)
        .map(|(at, cell)| cell_view(book, at, cell, &mut used))
        .collect();
    (cells, styles_of(book, &used))
}

/// Whether two styles of the workbook look the same (for tests and for
/// telling a patch that changes nothing).
pub fn same_look(a: &CellStyle, b: &CellStyle) -> bool {
    a.looks_like(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use aster_sheets::{SheetBuilder, style::Font};
    use std::sync::Arc;

    fn book() -> Workbook {
        let mut sheet = SheetBuilder::new("Sheet1", SheetKind::Worksheet);
        sheet.push(0, Cell::new(0, Value::Text("名前".into())));
        let mut number = Cell::new(1, Value::Number(98.5));
        number.style = 1;
        sheet.push(0, number);
        let mut formula = Cell::new(2, Value::Empty);
        formula.formula = Some(Arc::from("A1+1"));
        sheet.push(0, formula);
        let mut blank = Cell::new(3, Value::Empty);
        blank.style = 2;
        sheet.push(0, blank);
        Workbook {
            sheets: vec![sheet.finish()],
            styles: vec![
                CellStyle::default(),
                CellStyle {
                    format: Arc::new(aster_sheets::Format::parse("0.00")),
                    ..CellStyle::default()
                },
                CellStyle {
                    font: Arc::new(Font {
                        bold: true,
                        size: 14.0,
                        ..Font::default()
                    }),
                    fill: Some([0xDD, 0xD5, 0xF7, 0xFF]),
                    align: Some(HAlign::Center),
                    ..CellStyle::default()
                },
            ],
            ..Workbook::default()
        }
    }

    #[test]
    fn cells_show_what_the_grid_shows() {
        let book = book();
        let sheet = &book.sheets[0];
        let (cells, styles) = cells_in(&book, sheet, CellRange::parse("A1:D1").unwrap());
        assert_eq!(cells.len(), 4);
        assert_eq!(cells[0].t.as_deref(), Some("名前"));
        assert_eq!(cells[0].k, None);
        assert_eq!(cells[1].t.as_deref(), Some("98.50"));
        assert_eq!(cells[1].k, Some(CellKind::Number));
        assert_eq!(cells[1].i.as_deref(), Some("98.5"));
        assert_eq!(cells[1].s, Some(1));
        // A formula without a result shows nothing yet but has its text.
        assert_eq!(cells[2].t, None);
        assert_eq!(cells[2].i.as_deref(), Some("=A1+1"));
        // A cell with only a style.
        assert_eq!((cells[3].t.clone(), cells[3].s), (None, Some(2)));
        assert_eq!(styles.len(), 2);
        assert_eq!(styles["1"].number_format.as_deref(), Some("0.00"));
        let loud = &styles["2"];
        assert_eq!(loud.bold, Some(true));
        assert_eq!(loud.fill.as_deref(), Some("#ddd5f7"));
        assert_eq!(loud.align, Some(Align::Center));
        assert_eq!(loud.font_size, Some(14.0));
    }

    #[test]
    fn a_range_is_cut_to_what_one_call_answers() {
        let tall = Range {
            r0: 5,
            c0: 0,
            r1: 1_000_000,
            c1: 3,
        };
        let cut = answerable(tall).unwrap();
        assert_eq!(cut.first, CellRef::new(5, 0));
        assert_eq!(cut.last, CellRef::new(5 + 5_000 - 1, 3));
        let wide = Range {
            r0: 0,
            c0: 0,
            r1: 9,
            c1: 16_383,
        };
        assert_eq!(answerable(wide).unwrap().last.row, 0);
        assert!(
            answerable(Range {
                r0: 3,
                c0: 0,
                r1: 2,
                c1: 0
            })
            .is_none()
        );
        assert!(
            answerable(Range {
                r0: 2_000_000,
                c0: 0,
                r1: 2_000_001,
                c1: 0
            })
            .is_none()
        );
    }

    #[test]
    fn colours_read_and_write() {
        assert_eq!(parse_hex("#7C5ce0"), Some([0x7C, 0x5C, 0xE0, 0xFF]));
        assert_eq!(hex([0x7C, 0x5C, 0xE0, 0xFF]), "#7c5ce0");
        for bad in ["7c5ce0", "#7c5ce", "#7c5ce0f", "#gggggg", "#7c5cé0"] {
            assert_eq!(parse_hex(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_sheets_shape_lists_only_sizes_that_differ() {
        let mut sheet = SheetBuilder::new("S", SheetKind::Worksheet);
        sheet.push(2, Cell::new(4, Value::Number(1.0)));
        sheet.row_sizes.set(0, 1, 28.0);
        sheet.columns.set(3, 5, 90.0);
        sheet.frozen = (1, 0);
        let sheet = sheet.finish();
        let meta = sheet_meta(&sheet, 7);
        assert_eq!((meta.id, meta.rows, meta.cols), (7, 3, 5));
        assert_eq!(meta.row_heights, vec![(0, 28.0)]);
        assert_eq!(meta.col_widths, vec![(3, 90.0), (4, 90.0)]);
        assert_eq!(meta.frozen_rows, 1);
    }
}
