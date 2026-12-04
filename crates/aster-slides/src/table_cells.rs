//! Ranges of table cells on the clipboard.
//!
//! A range is copied as a small table ([`Table::extract`], held by a
//! [`crate::clip::CellClip`]) and as tab-separated text ([`Table::range_text`]).
//! Pasting puts the cells one by one from an anchor cell on, growing the
//! table by rows and columns where the range does not fit, as PowerPoint
//! does ([`Table::paste_cells`]); text with tabs and line breaks goes one
//! field to a cell the same way ([`Table::paste_text`]).
//!
//! A pasted cell carries only what the copied cell itself says: its own
//! fill (or none), its own lines, its margins, anchor and direction, its
//! text with the runs' own formats. What the table style gave the copied
//! cell by its place (the header's fill, the first column's text, a band)
//! is not carried: the cell looks as the target's style makes it at its
//! new place. A paste is refused
//! (and changes nothing) when it would cut a merged cell of the target
//! (the pasted area must hold such a cell whole or miss it) or make a table
//! larger than PowerPoint allows.

use crate::clip::plain_body;
use crate::edit::TextPos;
use crate::table::{MAX_TABLE_SIDE, Rect};
use crate::{CellRange, Table, TableCell, TextBody};

/// Why cells were not pasted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellsPasteError {
    /// A merged cell of the table would be cut in two by the pasted area.
    CutsMergedCells,
    /// The table would get more than 75 rows or columns.
    TooLarge,
    /// There is nothing to paste.
    Empty,
}

impl Table {
    /// The cells of `range` (widened over merged cells) as a table of their
    /// own: the widths of the columns and heights of the rows, the cells with
    /// their spans, and no memory of where in the file they were.
    pub fn extract(&self, range: CellRange) -> Table {
        let range = self.widen(range);
        let (r1, c1) = (
            range.last.0.min(self.rows.len().saturating_sub(1)),
            range.last.1.min(self.columns.len().saturating_sub(1)),
        );
        let (r0, c0) = (range.first.0.min(r1), range.first.1.min(c1));
        let mut out = Table {
            columns: self.columns.get(c0..=c1).unwrap_or_default().to_vec(),
            rows: Vec::new(),
            flags: self.flags,
            style: self.style.clone(),
            style_id: self.style_id.clone(),
            base_levels: self.base_levels.clone(),
            column_origin: Vec::new(),
            source: None,
            styles: self.styles.clone(),
        };
        out.column_origin = vec![None; out.columns.len()];
        for row in self.rows.get(r0..=r1).unwrap_or_default() {
            let cells = row.cells.get(c0..=c1).unwrap_or_default();
            out.rows.push(crate::TableRow {
                height: row.height,
                cells: cells
                    .iter()
                    .map(|cell| TableCell {
                        origin: None,
                        ..cell.clone()
                    })
                    .collect(),
                origin: None,
            });
        }
        out
    }

    /// The text of the cells of `range`: a tab between cells, a line break
    /// between rows; a cell with a tab, a line break or a leading quote in
    /// it is quoted as spreadsheets do. Cells a merged cell covers are left
    /// out.
    pub fn range_text(&self, range: CellRange) -> String {
        let range = self.widen(range);
        let mut rows = Vec::new();
        for r in range.first.0..=range.last.0 {
            let fields: Vec<String> = (range.first.1..=range.last.1)
                .filter_map(|c| self.cell((r, c)).filter(|cell| !cell.merged))
                .map(|cell| {
                    field_text(
                        &cell
                            .text
                            .as_ref()
                            .map(TextBody::plain_text)
                            .unwrap_or_default(),
                    )
                })
                .collect();
            rows.push(fields.join("\t"));
        }
        rows.join("\n")
    }

    /// Paste the cells of `clip` with their top left cell at `at`. With
    /// `fill`, a range of this table whose size is a multiple of the clip's,
    /// the clip is repeated to fill that range instead. Rows and columns
    /// are added where the table is too small (the new ones as high and as
    /// wide as the clip's). Returns the range the cells now cover. Nothing
    /// changes on an error.
    pub fn paste_cells(
        &mut self,
        at: (usize, usize),
        clip: &Table,
        fill: Option<CellRange>,
    ) -> Result<CellRange, CellsPasteError> {
        let (cr, cc) = (clip.rows.len(), clip.columns.len());
        if cr == 0 || cc == 0 {
            return Err(CellsPasteError::Empty);
        }
        let (origin, tiles) = match fill.map(|range| self.widen(range)) {
            Some(range)
                if (range.last.0 - range.first.0 + 1) % cr == 0
                    && (range.last.1 - range.first.1 + 1) % cc == 0 =>
            {
                (
                    range.first,
                    (
                        (range.last.0 - range.first.0 + 1) / cr,
                        (range.last.1 - range.first.1 + 1) / cc,
                    ),
                )
            }
            _ => (self.merge_origin(at), (1, 1)),
        };
        let (end_r, end_c) = (origin.0 + tiles.0 * cr, origin.1 + tiles.1 * cc);
        let mut t = self.clone();
        t.grow_to(end_r, end_c)?;
        for r in self.rows.len()..t.rows.len() {
            t.rows[r].height = clip.rows[(r - origin.0) % cr].height.max(1);
        }
        for c in self.columns.len()..t.columns.len() {
            t.columns[c] = clip.columns[(c - origin.1) % cc].max(1);
        }
        // The merged cells of the target the area touches must be inside it.
        let mut rects = t.rects();
        let mut cut = false;
        rects.retain(|rect| {
            let overlaps = rect[0].0 < end_r
                && rect[0].1 > origin.0
                && rect[1].0 < end_c
                && rect[1].1 > origin.1;
            if !overlaps {
                return true;
            }
            let inside = rect[0].0 >= origin.0
                && rect[0].1 <= end_r
                && rect[1].0 >= origin.1
                && rect[1].1 <= end_c;
            cut |= !inside;
            false
        });
        if cut {
            return Err(CellsPasteError::CutsMergedCells);
        }
        let clip_rects = clip.rects();
        for tr in 0..tiles.0 {
            for tc in 0..tiles.1 {
                for (i, row) in clip.rows.iter().enumerate() {
                    for (j, src) in row.cells.iter().enumerate().take(cc) {
                        let at = (origin.0 + tr * cr + i, origin.1 + tc * cc + j);
                        let Some(target) = t.cell_mut(at) else {
                            continue;
                        };
                        let mut cell = src.clone();
                        // The cell of the file stays that cell, with what
                        // changed; a new one is new.
                        cell.origin = target.origin;
                        // `src.own_fill` and `src.own_borders` are kept as
                        // they are: only what the cell set itself.
                        cell.text = src.text.as_ref().map(plain_body);
                        *target = cell;
                    }
                }
                for rect in &clip_rects {
                    rects.push(shifted(*rect, origin.0 + tr * cr, origin.1 + tc * cc));
                }
            }
        }
        t.set_rects(&rects);
        t.restyle();
        *self = t;
        Ok(CellRange::new(origin, (end_r - 1, end_c - 1)))
    }

    /// Paste text with tabs and line breaks: one field to a cell, one line
    /// to a row, from `at` on; the table grows by rows and columns as
    /// needed. A cell a merged cell covers is skipped. Returns the range
    /// the text covers.
    pub fn paste_text(
        &mut self,
        at: (usize, usize),
        text: &str,
    ) -> Result<CellRange, CellsPasteError> {
        let grid = parse_fields(text);
        let width = grid.iter().map(Vec::len).max().unwrap_or(0);
        if grid.is_empty() || width == 0 {
            return Err(CellsPasteError::Empty);
        }
        let origin = self.merge_origin(at);
        let (end_r, end_c) = (origin.0 + grid.len(), origin.1 + width);
        let mut t = self.clone();
        t.grow_to(end_r, end_c)?;
        let base = t.base_levels.clone();
        for (i, fields) in grid.iter().enumerate() {
            for (j, field) in fields.iter().enumerate() {
                let Some(cell) = t.cell_mut((origin.0 + i, origin.1 + j)) else {
                    continue;
                };
                if cell.merged {
                    continue;
                }
                let body = cell.text.get_or_insert_with(|| TextBody {
                    levels: base.clone(),
                    ..TextBody::default()
                });
                body.ensure_paragraph();
                if body.plain_text() == *field {
                    continue;
                }
                let end = body.end();
                body.delete(TextPos::default(), end);
                body.insert(TextPos::default(), field);
            }
        }
        *self = t;
        Ok(CellRange::new(origin, (end_r - 1, end_c - 1)))
    }

    /// Rows and columns added at the end until the table has `rows` by
    /// `columns` cells; a new one looks like the last.
    fn grow_to(&mut self, rows: usize, columns: usize) -> Result<(), CellsPasteError> {
        if rows > MAX_TABLE_SIDE || columns > MAX_TABLE_SIDE {
            return Err(CellsPasteError::TooLarge);
        }
        while self.rows.len() < rows {
            let n = self.rows.len();
            if n == 0 || !self.insert_row(n, n - 1) {
                return Err(CellsPasteError::TooLarge);
            }
        }
        while self.columns.len() < columns {
            let n = self.columns.len();
            if n == 0 || !self.insert_column(n, n - 1) {
                return Err(CellsPasteError::TooLarge);
            }
        }
        Ok(())
    }

    /// A new table made of the cells of a clip. The whole table keeps its
    /// style and options; a part of one has every look written into its cells,
    /// since the style would give them a look by another position.
    pub fn from_cells(clip: &Table, whole: bool) -> Table {
        let mut out = crate::clip::table_as_new(clip);
        if !whole || out.style.is_none() {
            out.style = None;
            out.style_id = None;
            out.flags = Default::default();
            out.base_levels = None;
            for cell in out.rows.iter_mut().flat_map(|row| row.cells.iter_mut()) {
                cell.own_fill = Some(cell.fill.clone());
                cell.own_borders = [true; 4];
            }
        }
        out
    }
}

fn shifted(rect: Rect, rows: usize, columns: usize) -> Rect {
    [
        (rect[0].0 + rows, rect[0].1 + rows),
        (rect[1].0 + columns, rect[1].1 + columns),
    ]
}

/// A field as written on the clipboard: quoted when it has a tab, a line
/// break or starts with a quote.
fn field_text(text: &str) -> String {
    if text.contains(['\t', '\n', '\r']) || text.starts_with('"') {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_owned()
    }
}

/// Tab-separated text as rows of fields: a field that starts with a quote
/// runs to the closing quote (`""` is a quote), so it may hold tabs and line
/// breaks; a line break ends a row; one at the very end ends nothing more.
pub fn parse_fields(text: &str) -> Vec<Vec<String>> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut at_start = true;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' if at_start => {
                while let Some(inner) = chars.next() {
                    if inner == '"' {
                        if chars.peek() == Some(&'"') {
                            chars.next();
                            field.push('"');
                        } else {
                            break;
                        }
                    } else {
                        field.push(inner);
                    }
                }
                at_start = false;
            }
            '\t' => {
                row.push(std::mem::take(&mut field));
                at_start = true;
            }
            '\n' => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
                at_start = true;
            }
            other => {
                field.push(other);
                at_start = false;
            }
        }
    }
    if !row.is_empty() || !field.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Fill, Outline, SlideLook, TableStyle};

    fn table(rows: usize, cols: usize) -> Table {
        let style =
            TableStyle::medium_style_2([0x44, 0x72, 0xC4, 0xff], [0xff; 4], [0, 0, 0, 0xff]);
        Table::new_table(
            rows,
            cols,
            (cols as i64 * 1_000_000, rows as i64 * 400_000),
            style,
            &SlideLook::default(),
        )
        .unwrap()
    }

    fn put(table: &mut Table, at: (usize, usize), text: &str) {
        let cell = table.cell_mut(at).unwrap();
        let body = cell.text.as_mut().unwrap();
        body.paragraphs[0].runs = vec![crate::Run::new(text, 18.0)];
    }

    fn text(table: &Table, at: (usize, usize)) -> String {
        table
            .cell(at)
            .and_then(|c| c.text.as_ref())
            .map(TextBody::plain_text)
            .unwrap_or_default()
    }

    #[test]
    fn fields_are_split_at_tabs_and_lines_with_quotes() {
        assert_eq!(
            parse_fields("a\tb\r\nc\td\n"),
            vec![vec!["a", "b"], vec!["c", "d"]]
        );
        assert_eq!(parse_fields("a\t"), vec![vec!["a", ""]]);
        assert_eq!(parse_fields("x"), vec![vec!["x"]]);
        assert!(parse_fields("").is_empty());
        assert_eq!(
            parse_fields("\"one\ttwo\"\t\"say \"\"hi\"\"\"\n3"),
            vec![vec!["one\ttwo", "say \"hi\""], vec!["3"]]
        );
        // An unclosed quote takes the rest.
        assert_eq!(parse_fields("\"open\tmore"), vec![vec!["open\tmore"]]);
        assert_eq!(field_text("a\tb"), "\"a\tb\"");
        assert_eq!(field_text("plain"), "plain");
    }

    #[test]
    fn a_range_is_extracted_and_written_as_text() {
        let mut t = table(3, 3);
        put(&mut t, (1, 1), "x");
        put(&mut t, (1, 2), "y\nz");
        assert!(t.merge(CellRange::new((2, 0), (2, 1))));
        let range = CellRange::new((1, 1), (2, 2));
        assert_eq!(t.range_text(range), "\tx\t\"y\nz\"\n\t");
        let part = t.extract(range);
        assert_eq!((part.rows.len(), part.columns.len()), (2, 3));
        // The merge reaches out of the range: the range was widened.
        assert_eq!(part.cell((1, 0)).unwrap().span, (2, 1));
        assert_eq!(part.rows[0].origin, None);
        assert_eq!(part.cell((1, 1)).map(|_| ()), Some(()));
        let small = t.extract(CellRange::new((0, 1), (1, 2)));
        assert_eq!((small.rows.len(), small.columns.len()), (2, 2));
        assert_eq!(text(&small, (1, 0)), "x");
    }

    #[test]
    fn cells_are_pasted_from_the_anchor_and_the_table_grows() {
        let mut t = table(3, 2);
        let mut src = table(2, 2);
        put(&mut src, (0, 0), "h1");
        put(&mut src, (1, 1), "b2");
        src.set_fill(
            CellRange::new((1, 1), (1, 1)),
            Some(Some(Fill::Solid([1, 2, 3, 0xff]))),
        );
        let clip = src.extract(CellRange::new((0, 0), (1, 1)));
        let done = t.paste_cells((2, 1), &clip, None).unwrap();
        assert_eq!(done, CellRange::new((2, 1), (3, 2)));
        assert_eq!((t.rows.len(), t.columns.len()), (4, 3));
        assert_eq!(text(&t, (2, 1)), "h1");
        assert_eq!(text(&t, (3, 2)), "b2");
        assert_eq!(
            t.cell((3, 2)).unwrap().fill,
            Some(Fill::Solid([1, 2, 3, 0xff]))
        );
        assert_eq!(t.columns[2], 1_000_000);
        // The header's style look did not come: the cell follows this
        // table's style at its new place.
        assert_eq!(t.cell((2, 1)).unwrap().own_fill, None);
        assert_eq!(
            t.cell((2, 1)).unwrap().fill,
            table(4, 3).cell((2, 1)).unwrap().fill
        );
        assert_ne!(
            t.cell((2, 1)).unwrap().fill,
            Some(Fill::Solid([0x44, 0x72, 0xC4, 0xff]))
        );
        assert_eq!(t.cell((0, 0)).unwrap().own_fill, None);
        let band = table(3, 2);
        let body = band.extract(CellRange::new((1, 0), (1, 1)));
        let mut t2 = table(4, 2);
        t2.paste_cells((3, 0), &body, None).unwrap();
        assert_eq!(t2.cell((3, 0)).unwrap().own_fill, None);
        // Onto the other band it follows the style there too.
        t2.paste_cells((2, 0), &body, None).unwrap();
        assert_eq!(t2.cell((2, 0)).unwrap().own_fill, None);
        assert_eq!(
            t2.cell((2, 0)).unwrap().fill,
            table(4, 2).cell((2, 0)).unwrap().fill
        );
    }

    #[test]
    fn a_pasted_cell_does_not_remember_the_source_it_looked_like() {
        let mut src = table(2, 2);
        put(&mut src, (0, 0), "head");
        let clip = src.extract(CellRange::new((0, 0), (0, 0)));
        let mut t = table(3, 2);
        t.paste_cells((2, 0), &clip, None).unwrap();
        // Header text is bold in the header, not in a body row here.
        let body = t.cell((2, 0)).unwrap().text.as_ref().unwrap();
        assert!(!body.paragraphs[0].runs[0].bold);
        assert!(body.paragraphs[0].runs[0].source.is_none());
    }

    #[test]
    fn a_clip_fills_a_selected_range_when_it_fits_in_whole() {
        let mut t = table(4, 4);
        let mut src = table(1, 2);
        put(&mut src, (0, 0), "a");
        put(&mut src, (0, 1), "b");
        let clip = src.extract(CellRange::new((0, 0), (0, 1)));
        let done = t
            .paste_cells((1, 0), &clip, Some(CellRange::new((1, 0), (2, 3))))
            .unwrap();
        assert_eq!(done, CellRange::new((1, 0), (2, 3)));
        for r in 1..=2 {
            assert_eq!(text(&t, (r, 0)), "a");
            assert_eq!(text(&t, (r, 1)), "b");
            assert_eq!(text(&t, (r, 2)), "a");
            assert_eq!(text(&t, (r, 3)), "b");
        }
        // A range that is not a multiple takes the anchor only.
        let mut t = table(4, 4);
        let done = t
            .paste_cells((1, 0), &clip, Some(CellRange::new((1, 0), (2, 2))))
            .unwrap();
        assert_eq!(done, CellRange::new((1, 0), (1, 1)));
    }

    #[test]
    fn merges_come_with_the_cells_and_a_cut_merge_is_refused() {
        let mut src = table(2, 3);
        assert!(src.merge(CellRange::new((0, 0), (0, 1))));
        put(&mut src, (0, 0), "wide");
        let clip = src.extract(CellRange::new((0, 0), (1, 1)));
        let mut t = table(3, 3);
        t.paste_cells((1, 1), &clip, None).unwrap();
        assert_eq!(t.cell((1, 1)).unwrap().span, (2, 1));
        assert!(t.cell((1, 2)).unwrap().merged);
        assert_eq!(text(&t, (1, 1)), "wide");

        // The target has a merged cell the area would cut.
        let mut t = table(3, 3);
        assert!(t.merge(CellRange::new((0, 1), (1, 2))));
        let before = t.clone();
        let one = table(1, 1).extract(CellRange::new((0, 0), (0, 0)));
        let two = table(1, 2).extract(CellRange::new((0, 0), (0, 1)));
        assert_eq!(
            t.paste_cells((1, 0), &two, None),
            Err(CellsPasteError::CutsMergedCells)
        );
        assert_eq!(t, before);
        // An area that holds the merged cell whole replaces it.
        let wide = table(2, 3).extract(CellRange::new((0, 0), (1, 2)));
        t.paste_cells((0, 0), &wide, None).unwrap();
        assert!(!t.is_merged((0, 1)));
        // A single cell onto a merged one is a cut as well.
        let mut t = table(3, 3);
        assert!(t.merge(CellRange::new((0, 1), (1, 2))));
        assert_eq!(
            t.paste_cells((1, 2), &one, None),
            Err(CellsPasteError::CutsMergedCells)
        );
    }

    #[test]
    fn too_big_or_empty_pastes_change_nothing() {
        let mut t = table(74, 2);
        let clip = table(3, 1).extract(CellRange::new((0, 0), (2, 0)));
        let before = t.clone();
        assert_eq!(
            t.paste_cells((73, 0), &clip, None),
            Err(CellsPasteError::TooLarge)
        );
        assert_eq!(t, before);
        let none = Table::default();
        assert_eq!(
            t.paste_cells((0, 0), &none, None),
            Err(CellsPasteError::Empty)
        );
        assert_eq!(t.paste_text((0, 0), ""), Err(CellsPasteError::Empty));
        let long = "x\n".repeat(80);
        assert_eq!(t.paste_text((0, 0), &long), Err(CellsPasteError::TooLarge));
    }

    #[test]
    fn text_goes_one_field_to_a_cell_and_the_table_grows() {
        let mut t = table(2, 2);
        put(&mut t, (1, 1), "old");
        let done = t.paste_text((1, 1), "a\tb\tc\nd\te\tf\n").unwrap();
        assert_eq!(done, CellRange::new((1, 1), (2, 3)));
        assert_eq!((t.rows.len(), t.columns.len()), (3, 4));
        assert_eq!(text(&t, (1, 1)), "a");
        assert_eq!(text(&t, (1, 3)), "c");
        assert_eq!(text(&t, (2, 2)), "e");
        assert_eq!(text(&t, (0, 0)), "");
        // A merged cell in the way keeps its shape and is not written over
        // where it is covered.
        let mut t = table(2, 3);
        assert!(t.merge(CellRange::new((0, 0), (0, 1))));
        t.paste_text((0, 0), "p\tq\tr").unwrap();
        assert_eq!(text(&t, (0, 0)), "p");
        assert_eq!(text(&t, (0, 1)), "");
        assert_eq!(text(&t, (0, 2)), "r");
        assert_eq!(t.cell((0, 0)).unwrap().span, (2, 1));
    }

    /// A table with the first column and header row options on.
    fn headed(rows: usize, cols: usize) -> Table {
        let mut t = table(rows, cols);
        assert!(t.set_option(crate::table_options::TableOption::FirstColumn, true));
        t
    }

    #[test]
    fn cells_of_the_first_column_and_the_header_carry_no_style_look() {
        let mut t = headed(4, 3);
        // (2,0) is dark by the first column; (2,1) has no fill of its own.
        let dark = t.cell((2, 0)).unwrap().fill.clone();
        assert!(dark.is_some());
        let clip = t.extract(CellRange::new((2, 0), (2, 1)));
        t.paste_cells((3, 1), &clip, None).unwrap();
        let pasted = t.cell((3, 1)).unwrap();
        assert_eq!(pasted.own_fill, None);
        assert_eq!(pasted.own_borders, [false; 4]);
        assert_eq!(pasted.fill, headed(4, 3).cell((3, 1)).unwrap().fill);
        assert_ne!(pasted.fill, dark);
        // The header into the body and back.
        let head = t.extract(CellRange::new((0, 0), (0, 2)));
        t.paste_cells((2, 0), &head, None).unwrap();
        assert!(t.cell((2, 1)).unwrap().own_fill.is_none());
        assert_eq!(
            t.cell((2, 1)).unwrap().fill,
            headed(4, 3).cell((2, 1)).unwrap().fill
        );
        let body = t.extract(CellRange::new((1, 1), (1, 2)));
        t.paste_cells((0, 1), &body, None).unwrap();
        assert!(t.cell((0, 1)).unwrap().own_fill.is_none());
        assert_eq!(
            t.cell((0, 1)).unwrap().fill,
            headed(4, 3).cell((0, 1)).unwrap().fill
        );
        // Into another table with another style.
        let mut other = table(3, 3);
        other.paste_cells((1, 1), &clip, None).unwrap();
        assert_eq!(other.cell((1, 1)).unwrap().own_fill, None);
    }

    #[test]
    fn a_fill_and_lines_the_cell_set_itself_come_along() {
        use crate::table_borders::Edges;
        let mut src = headed(3, 3);
        src.set_fill(
            CellRange::new((2, 1), (2, 1)),
            Some(Some(Fill::Solid([1, 2, 3, 0xff]))),
        );
        // One explicitly empty fill: no fill whatever the style says.
        src.set_fill(CellRange::new((2, 2), (2, 2)), Some(None));
        assert!(src.set_borders(
            CellRange::new((2, 1), (2, 1)),
            Edges::TOP,
            Some(Outline::new([9, 9, 9, 0xff], 12_700)),
        ));
        let clip = src.extract(CellRange::new((2, 1), (2, 2)));
        let mut t = headed(4, 4);
        t.paste_cells((1, 1), &clip, None).unwrap();
        let a = t.cell((1, 1)).unwrap();
        assert_eq!(a.own_fill, Some(Some(Fill::Solid([1, 2, 3, 0xff]))));
        assert_eq!(a.fill, Some(Fill::Solid([1, 2, 3, 0xff])));
        let from = src.cell((2, 1)).unwrap();
        assert!(from.own_borders.iter().any(|own| *own));
        assert_eq!(a.own_borders, from.own_borders);
        assert_eq!(a.borders, from.borders);
        let b = t.cell((1, 2)).unwrap();
        assert_eq!(b.own_fill, Some(None));
        assert_eq!(b.fill, None);
        assert_eq!(b.own_borders, [false; 4]);
    }

    #[test]
    fn a_part_of_a_table_becomes_a_table_with_every_look_in_its_cells() {
        let mut src = table(3, 2);
        put(&mut src, (0, 0), "h");
        let clip = src.extract(CellRange::new((0, 0), (1, 1)));
        let new = Table::from_cells(&clip, false);
        assert!(new.style.is_none() && new.style_id.is_none());
        assert_eq!(
            new.cell((0, 0)).unwrap().fill,
            src.cell((0, 0)).unwrap().fill
        );
        assert_eq!(
            new.cell((0, 0)).unwrap().own_fill,
            Some(src.cell((0, 0)).unwrap().fill.clone())
        );
        assert!(new.cell((0, 0)).unwrap().own_borders.iter().all(|b| *b));
        let whole = Table::from_cells(&src.extract(CellRange::new((0, 0), (2, 1))), true);
        assert!(whole.style.is_some());
        assert!(whole.flags.first_row);
        let _ = Outline::default();
    }
}
