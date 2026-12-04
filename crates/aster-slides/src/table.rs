//! Tables: the style a cell takes from its position, and the structure
//! edits (rows, columns, merges, fills, sizes).
//!
//! A table's look comes from its style (`a:tableStyleId`) by position: the
//! first row, the banded rows, the first and last column and so on. The
//! reader resolves the style once into a [`TableStyle`] with final colours
//! and every cell shows the result of [`TableStyle::resolve`]. What a cell
//! sets itself (a fill, an edge) is kept apart (`own_fill`, `own_borders`),
//! so that after rows or columns come or go [`Table::restyle`] gives every
//! cell the look its new position asks for and leaves what the user chose.
//!
//! Merged cells are rectangles: the cell at the top left has the span, the
//! cells it covers are marked `merged`. Every structure edit works on the
//! list of rectangles and writes the spans and marks back, so they stay
//! consistent.
//!
//! The saver tells what was edited by comparing a table with the one as
//! read ([`TableSource`]); `origin` on rows and cells and `column_origin`
//! say which row, cell and column of the file each one is.

use std::sync::Arc;

use crate::{
    Anchor, Fill, Frame, Geometry, Levels, Outline, Paragraph, Rgba, Role, Shape, SlideLook, Table,
    TableCell, TableRow, TextBody,
};

/// The most rows or columns PowerPoint allows.
pub const MAX_TABLE_SIDE: usize = 75;
/// The height of a row of a new table: 0.4 inch.
pub const NEW_ROW_HEIGHT: i64 = 370_840;
/// PowerPoint's default table style, "Medium Style 2 - Accent 1".
pub const DEFAULT_STYLE_ID: &str = "{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}";

/// Which parts of the style a table switches on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct TableFlags {
    pub first_row: bool,
    pub last_row: bool,
    pub first_col: bool,
    pub last_col: bool,
    pub band_row: bool,
    pub band_col: bool,
}

/// A part of a table style.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StylePart {
    Whole,
    Band1H,
    Band2H,
    Band1V,
    Band2V,
    FirstCol,
    LastCol,
    FirstRow,
    LastRow,
}

/// What one part of a style gives its cells. `Some(None)` is "none on
/// purpose" (a part with no fill, no line); `None` is "says nothing".
#[derive(Clone, Debug, PartialEq, Default)]
pub struct PartLook {
    pub fill: Option<Option<Fill>>,
    /// Left, top, right, bottom, then the lines between cells: inside
    /// horizontal and inside vertical.
    pub borders: [Option<Option<Outline>>; 6],
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub color: Option<Rgba>,
}

/// A table style with final colours.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct TableStyle {
    pub parts: Vec<(StylePart, PartLook)>,
}

/// What the style gives one cell.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct CellStyle {
    pub fill: Option<Fill>,
    pub borders: [Option<Outline>; 4],
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub color: Option<Rgba>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Region {
    Table,
    Row,
    Column,
}

impl TableStyle {
    fn part(&self, which: StylePart) -> Option<&PartLook> {
        self.parts
            .iter()
            .find(|(part, _)| *part == which)
            .map(|(_, look)| look)
    }

    /// The look of the cell at row `r`, column `c` of a table of `rows` by
    /// `cols`, spanning `span` (columns, rows).
    pub fn resolve(
        &self,
        flags: TableFlags,
        (r, c): (usize, usize),
        (rows, cols): (usize, usize),
        span: (u32, u32),
    ) -> CellStyle {
        // The parts that apply, later ones winning.
        let mut parts: Vec<(&PartLook, Region)> = Vec::new();
        let mut add = |which: StylePart, region: Region| {
            if let Some(part) = self.part(which) {
                parts.push((part, region));
            }
        };
        add(StylePart::Whole, Region::Table);
        let body_row = r >= usize::from(flags.first_row) && !(flags.last_row && r + 1 == rows);
        if flags.band_row && body_row {
            let band = r - usize::from(flags.first_row);
            add(
                if band % 2 == 0 {
                    StylePart::Band1H
                } else {
                    StylePart::Band2H
                },
                Region::Row,
            );
        }
        let body_col = c >= usize::from(flags.first_col) && !(flags.last_col && c + 1 == cols);
        if flags.band_col && body_col {
            let band = c - usize::from(flags.first_col);
            add(
                if band % 2 == 0 {
                    StylePart::Band1V
                } else {
                    StylePart::Band2V
                },
                Region::Column,
            );
        }
        if flags.first_col && c == 0 {
            add(StylePart::FirstCol, Region::Column);
        }
        if flags.last_col && c + 1 == cols {
            add(StylePart::LastCol, Region::Column);
        }
        if flags.last_row && r + 1 == rows {
            add(StylePart::LastRow, Region::Row);
        }
        if flags.first_row && r == 0 {
            add(StylePart::FirstRow, Region::Row);
        }
        let fill = parts
            .iter()
            .rev()
            .find_map(|(p, _)| p.fill.as_ref())
            .cloned()
            .flatten();
        // Edges: the part's outer line where the cell's edge is on the edge
        // of the part's area, its inside line elsewhere.
        let edges = [
            c == 0,
            r == 0,
            c + span.0 as usize >= cols,
            r + span.1 as usize >= rows,
        ];
        let mut borders = [None; 4];
        for (side, border) in borders.iter_mut().enumerate() {
            *border = parts
                .iter()
                .rev()
                .find_map(|(part, region)| {
                    let horizontal = side % 2 == 1;
                    let outer = match region {
                        Region::Table => edges[side],
                        Region::Row => horizontal || edges[side],
                        Region::Column => !horizontal || edges[side],
                    };
                    let slot = match (outer, horizontal) {
                        (true, _) => side,
                        (false, true) => 4,
                        (false, false) => 5,
                    };
                    part.borders[slot].as_ref()
                })
                .copied()
                .flatten();
        }
        CellStyle {
            fill,
            borders,
            bold: parts.iter().rev().find_map(|(p, _)| p.bold),
            italic: parts.iter().rev().find_map(|(p, _)| p.italic),
            color: parts.iter().rev().find_map(|(p, _)| p.color),
        }
    }

    /// PowerPoint's "Medium Style 2 - Accent 1" with `accent` (the theme's
    /// first accent colour), `light` (`lt1`) and `dark` (`dk1`) worked out.
    pub fn medium_style_2(accent: Rgba, light: Rgba, dark: Rgba) -> Self {
        let tint = |amount: f64| -> Rgba {
            let mix = |c: u8| (255.0 - (255.0 - f64::from(c)) * amount).round() as u8;
            [mix(accent[0]), mix(accent[1]), mix(accent[2]), accent[3]]
        };
        let line = |width: i64| Some(Some(Outline::new(light, width)));
        let solid = |color: Rgba| Some(Some(Fill::Solid(color)));
        let whole = PartLook {
            fill: solid(tint(0.2)),
            borders: [
                line(12_700),
                line(12_700),
                line(12_700),
                line(12_700),
                line(12_700),
                line(12_700),
            ],
            bold: None,
            italic: None,
            color: Some(dark),
        };
        let header = |side: Option<usize>| {
            let mut look = PartLook {
                fill: solid(accent),
                bold: Some(true),
                color: Some(light),
                ..PartLook::default()
            };
            if let Some(side) = side {
                look.borders[side] = line(38_100);
            }
            look
        };
        Self {
            parts: vec![
                (StylePart::Whole, whole),
                (
                    StylePart::Band1H,
                    PartLook {
                        fill: solid(tint(0.4)),
                        ..PartLook::default()
                    },
                ),
                (StylePart::Band2H, PartLook::default()),
                (
                    StylePart::Band1V,
                    PartLook {
                        fill: solid(tint(0.4)),
                        ..PartLook::default()
                    },
                ),
                (StylePart::Band2V, PartLook::default()),
                (StylePart::LastCol, header(None)),
                (StylePart::FirstCol, header(None)),
                (StylePart::LastRow, header(Some(1))),
                (StylePart::FirstRow, header(Some(3))),
            ],
        }
    }
}

/// A table as read: what saving compares against.
#[derive(Debug)]
pub struct TableSource {
    pub original: Table,
}

impl PartialEq for TableSource {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

/// A rectangle of cells: row range and column range, the end excluded.
pub(crate) type Rect = [(usize, usize); 2];

/// A range of cells of a table, corners included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellRange {
    pub first: (usize, usize),
    pub last: (usize, usize),
}

impl CellRange {
    pub fn new(a: (usize, usize), b: (usize, usize)) -> Self {
        Self {
            first: (a.0.min(b.0), a.1.min(b.1)),
            last: (a.0.max(b.0), a.1.max(b.1)),
        }
    }

    pub fn contains(&self, (r, c): (usize, usize)) -> bool {
        (self.first.0..=self.last.0).contains(&r) && (self.first.1..=self.last.1).contains(&c)
    }
}

impl Table {
    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    pub fn column_count(&self) -> usize {
        self.columns.len()
    }

    /// The width and height the columns and rows add up to, EMU.
    pub fn size(&self) -> (i64, i64) {
        (
            self.columns.iter().sum(),
            self.rows.iter().map(|row| row.height).sum(),
        )
    }

    pub fn cell(&self, (r, c): (usize, usize)) -> Option<&TableCell> {
        self.rows.get(r)?.cells.get(c)
    }

    pub fn cell_mut(&mut self, (r, c): (usize, usize)) -> Option<&mut TableCell> {
        self.rows.get_mut(r)?.cells.get_mut(c)
    }

    /// The cell that shows the cell at `at`: itself, or the top left cell
    /// of the merged cell that covers it.
    pub fn merge_origin(&self, at: (usize, usize)) -> (usize, usize) {
        for rect in self.rects() {
            if (rect[0].0..rect[0].1).contains(&at.0) && (rect[1].0..rect[1].1).contains(&at.1) {
                return (rect[0].0, rect[1].0);
            }
        }
        at
    }

    /// The range a selection from `a` to `b` covers once merged cells it
    /// touches are included whole, as PowerPoint widens it.
    pub fn widen(&self, range: CellRange) -> CellRange {
        let mut range = range;
        let rects = self.rects();
        loop {
            let mut grown = range;
            for rect in &rects {
                let (r0, r1) = (rect[0].0, rect[0].1 - 1);
                let (c0, c1) = (rect[1].0, rect[1].1 - 1);
                let overlaps = r0 <= range.last.0
                    && r1 >= range.first.0
                    && c0 <= range.last.1
                    && c1 >= range.first.1;
                if overlaps {
                    grown.first = (grown.first.0.min(r0), grown.first.1.min(c0));
                    grown.last = (grown.last.0.max(r1), grown.last.1.max(c1));
                }
            }
            if grown == range {
                return range;
            }
            range = grown;
        }
    }

    /// The merged cells as rectangles.
    pub(crate) fn rects(&self) -> Vec<Rect> {
        let (rows, cols) = (self.rows.len(), self.columns.len());
        let mut out = Vec::new();
        for (r, row) in self.rows.iter().enumerate() {
            for (c, cell) in row.cells.iter().enumerate().take(cols) {
                if cell.merged || (cell.span.0 <= 1 && cell.span.1 <= 1) {
                    continue;
                }
                let r1 = (r + cell.span.1.max(1) as usize).min(rows);
                let c1 = (c + cell.span.0.max(1) as usize).min(cols);
                out.push([(r, r1), (c, c1)]);
            }
        }
        out
    }

    /// Write `rects` as the table's merges.
    pub(crate) fn set_rects(&mut self, rects: &[Rect]) {
        let (rows, cols) = (self.rows.len(), self.columns.len());
        for row in &mut self.rows {
            for cell in &mut row.cells {
                cell.span = (1, 1);
                cell.merged = false;
            }
        }
        for rect in rects {
            let (r0, c0) = (rect[0].0, rect[1].0);
            let (r1, c1) = (rect[0].1.min(rows), rect[1].1.min(cols));
            if r1 <= r0 || c1 <= c0 || (r1 - r0 == 1 && c1 - c0 == 1) {
                continue;
            }
            for r in r0..r1 {
                for c in c0..c1 {
                    if let Some(cell) = self.cell_mut((r, c)) {
                        if (r, c) == (r0, c0) {
                            cell.span = ((c1 - c0) as u32, (r1 - r0) as u32);
                        } else {
                            cell.merged = true;
                        }
                    }
                }
            }
        }
    }

    /// Give every cell the look its position asks for: the style's fill and
    /// edges where the cell sets none, and the style's text look.
    pub fn restyle(&mut self) {
        let (rows, cols) = (self.rows.len(), self.columns.len());
        let flags = self.flags;
        let style = self.style.clone();
        let base = self.base_levels.clone();
        for (r, row) in self.rows.iter_mut().enumerate() {
            let count = row.cells.len().min(cols);
            for (c, cell) in row.cells.iter_mut().enumerate().take(count) {
                let span = cell.span;
                let look = style
                    .as_ref()
                    .map(|style| style.resolve(flags, (r, c), (rows, cols), span))
                    .unwrap_or_default();
                cell.fill = match &cell.own_fill {
                    Some(own) => own.clone(),
                    None => look.fill.clone(),
                };
                for side in 0..4 {
                    if !cell.own_borders[side] {
                        cell.borders[side] = look.borders[side];
                    }
                }
                if let (Some(body), Some(base)) = (cell.text.as_mut(), base.as_ref()) {
                    restyle_text(body, base, &look);
                }
            }
        }
    }

    /// A new empty cell that looks like `reference`: its own fill and edges
    /// and the look of its text, without the text.
    fn blank_like(reference: &TableCell) -> TableCell {
        let text = reference.text.as_ref().map(|body| {
            let levels = body.level_looks();
            let mut paragraph = Paragraph::new_at(0, &levels);
            if let Some(first) = body.paragraphs.first() {
                paragraph.end = clean_end(&first.end);
                paragraph.end_size = first.end.size;
                paragraph.align = first.align;
            }
            TextBody {
                paragraphs: vec![paragraph],
                levels: body.levels.clone(),
                ..body.clone()
            }
        });
        TableCell {
            text,
            fill: reference.fill.clone(),
            borders: reference.borders,
            own_fill: reference.own_fill.clone(),
            own_borders: reference.own_borders,
            direction: reference.direction,
            ..TableCell::default()
        }
    }

    /// Insert a row before row `at` (`at` may be the row count); it looks
    /// like row `reference`. False when the table is at its limit or the
    /// numbers are out of range.
    pub fn insert_row(&mut self, at: usize, reference: usize) -> bool {
        let rows = self.rows.len();
        if rows >= MAX_TABLE_SIDE || at > rows || reference >= rows {
            return false;
        }
        let mut rects = self.rects();
        let cells: Vec<TableCell> = self.rows[reference]
            .cells
            .iter()
            .map(Self::blank_like)
            .collect();
        let height = self.rows[reference].height;
        self.rows.insert(
            at,
            TableRow {
                height,
                cells,
                origin: None,
            },
        );
        let reference_now = if at <= reference {
            reference + 1
        } else {
            reference
        };
        let mut extra = Vec::new();
        for rect in &mut rects {
            let (r0, r1) = rect[0];
            if r0 < at && at < r1 {
                rect[0].1 += 1;
            } else if r0 >= at {
                rect[0] = (r0 + 1, r1 + 1);
            }
            // A merge across one row of the reference row repeats.
            if rect[0] == (reference_now, reference_now + 1) {
                extra.push([(at, at + 1), rect[1]]);
            }
        }
        rects.extend(extra);
        self.set_rects(&rects);
        self.restyle();
        true
    }

    /// Insert a column before column `at`; it looks like column
    /// `reference`.
    pub fn insert_column(&mut self, at: usize, reference: usize) -> bool {
        let cols = self.columns.len();
        if cols >= MAX_TABLE_SIDE || at > cols || reference >= cols {
            return false;
        }
        let mut rects = self.rects();
        let width = self.columns[reference];
        self.columns.insert(at, width);
        self.column_origin
            .insert(at.min(self.column_origin.len()), None);
        for row in &mut self.rows {
            let new = match row.cells.get(reference) {
                Some(reference) => Self::blank_like(reference),
                None => TableCell::default(),
            };
            row.cells.insert(at.min(row.cells.len()), new);
        }
        let reference_now = if at <= reference {
            reference + 1
        } else {
            reference
        };
        let mut extra = Vec::new();
        for rect in &mut rects {
            let (c0, c1) = rect[1];
            if c0 < at && at < c1 {
                rect[1].1 += 1;
            } else if c0 >= at {
                rect[1] = (c0 + 1, c1 + 1);
            }
            if rect[1] == (reference_now, reference_now + 1) {
                extra.push([rect[0], (at, at + 1)]);
            }
        }
        rects.extend(extra);
        self.set_rects(&rects);
        self.restyle();
        true
    }

    /// Delete rows `first..=last`. False when that is every row (the
    /// caller deletes the table) or out of range.
    pub fn delete_rows(&mut self, first: usize, last: usize) -> bool {
        let rows = self.rows.len();
        if first > last || last >= rows || last - first + 1 >= rows {
            return false;
        }
        let rects = self.rects();
        self.rows.drain(first..=last);
        let rects = shrink(rects, 0, first, last + 1);
        self.set_rects(&rects);
        self.restyle();
        true
    }

    /// Delete columns `first..=last`.
    pub fn delete_columns(&mut self, first: usize, last: usize) -> bool {
        let cols = self.columns.len();
        if first > last || last >= cols || last - first + 1 >= cols {
            return false;
        }
        let rects = self.rects();
        self.columns.drain(first..=last);
        if self.column_origin.len() > last {
            self.column_origin.drain(first..=last);
        }
        for row in &mut self.rows {
            if row.cells.len() > last {
                row.cells.drain(first..=last);
            }
        }
        let rects = shrink(rects, 1, first, last + 1);
        self.set_rects(&rects);
        self.restyle();
        true
    }

    /// Merge the cells of `range` (widened over merged cells it touches)
    /// into one; the text of the others goes after the first one's. False
    /// when the range is one cell.
    pub fn merge(&mut self, range: CellRange) -> bool {
        let range = self.widen(range);
        let (rows, cols) = (self.rows.len(), self.columns.len());
        if range.last.0 >= rows || range.last.1 >= cols || range.first == range.last {
            return false;
        }
        let mut rects = self.rects();
        rects.retain(|rect| {
            !(rect[0].0 >= range.first.0
                && rect[0].1 <= range.last.0 + 1
                && rect[1].0 >= range.first.1
                && rect[1].1 <= range.last.1 + 1)
        });
        // The others' text joins the first cell's.
        let mut joined: Vec<Paragraph> = Vec::new();
        for r in range.first.0..=range.last.0 {
            for c in range.first.1..=range.last.1 {
                let Some(cell) = self.cell_mut((r, c)) else {
                    continue;
                };
                let Some(body) = cell.text.as_mut() else {
                    continue;
                };
                if (r, c) == range.first {
                    continue;
                }
                if !body.is_blank() {
                    joined.extend(body.paragraphs.iter().cloned());
                    let levels = body.level_looks();
                    body.paragraphs = vec![Paragraph::new_at(0, &levels)];
                }
            }
        }
        if !joined.is_empty()
            && let Some(first) = self.cell_mut(range.first)
        {
            let body = first.text.get_or_insert_with(TextBody::default);
            if body.is_blank() {
                body.paragraphs.clear();
            }
            body.paragraphs.extend(joined);
            body.renumber();
        }
        rects.push([
            (range.first.0, range.last.0 + 1),
            (range.first.1, range.last.1 + 1),
        ]);
        self.set_rects(&rects);
        self.restyle();
        true
    }

    /// Split the merged cell that covers `at` into its cells. False when it
    /// is not merged.
    pub fn split(&mut self, at: (usize, usize)) -> bool {
        let mut rects = self.rects();
        let before = rects.len();
        rects.retain(|rect| {
            !((rect[0].0..rect[0].1).contains(&at.0) && (rect[1].0..rect[1].1).contains(&at.1))
        });
        if rects.len() == before {
            return false;
        }
        self.set_rects(&rects);
        self.restyle();
        true
    }

    /// Whether a merged cell covers `at`.
    pub fn is_merged(&self, at: (usize, usize)) -> bool {
        self.merge_origin(at) != at || self.cell(at).is_some_and(|c| c.span.0 > 1 || c.span.1 > 1)
    }

    /// Fill the cells of `range`: `Some(fill)` or `Some(None)` for none;
    /// `None` gives the style's fill back. Merged cells covered by the
    /// range are filled too, so a merged cell shows one fill.
    pub fn set_fill(&mut self, range: CellRange, fill: Option<Option<Fill>>) -> bool {
        let mut changed = false;
        for r in range.first.0..=range.last.0 {
            for c in range.first.1..=range.last.1 {
                if let Some(cell) = self.cell_mut((r, c))
                    && cell.own_fill != fill
                {
                    cell.own_fill = fill.clone();
                    changed = true;
                }
            }
        }
        self.restyle();
        changed
    }

    /// Anchor the text of the cells of `range`.
    pub fn set_anchor(&mut self, range: CellRange, anchor: Anchor) -> bool {
        let mut changed = false;
        for r in range.first.0..=range.last.0 {
            for c in range.first.1..=range.last.1 {
                if let Some(body) = self.cell_mut((r, c)).and_then(|c| c.text.as_mut())
                    && body.anchor != anchor
                {
                    body.anchor = anchor;
                    changed = true;
                }
            }
        }
        changed
    }

    /// Make the rows `first..=last` equally high.
    pub fn distribute_rows(&mut self, first: usize, last: usize) -> bool {
        if first >= last || last >= self.rows.len() {
            return false;
        }
        let total: i64 = self.rows[first..=last].iter().map(|r| r.height).sum();
        let n = (last - first + 1) as i64;
        let mut changed = false;
        for (i, row) in self.rows[first..=last].iter_mut().enumerate() {
            let height = total / n + i64::from((i as i64) < total % n);
            changed |= row.height != height;
            row.height = height;
        }
        changed
    }

    /// Make the columns `first..=last` equally wide.
    pub fn distribute_columns(&mut self, first: usize, last: usize) -> bool {
        if first >= last || last >= self.columns.len() {
            return false;
        }
        let total: i64 = self.columns[first..=last].iter().sum();
        let n = (last - first + 1) as i64;
        let mut changed = false;
        for (i, width) in self.columns[first..=last].iter_mut().enumerate() {
            let new = total / n + i64::from((i as i64) < total % n);
            changed |= *width != new;
            *width = new;
        }
        changed
    }

    /// A new table of `rows` by `columns` in `style`, `size` EMU in all,
    /// first row and banded rows on. `None` when a number is out of range.
    pub fn new_table(
        rows: usize,
        columns: usize,
        size: (i64, i64),
        style: TableStyle,
        look: &SlideLook,
    ) -> Option<Table> {
        if !(1..=MAX_TABLE_SIDE).contains(&rows) || !(1..=MAX_TABLE_SIDE).contains(&columns) {
            return None;
        }
        let mut levels = (*look.text).clone();
        for level in &mut levels {
            level.color = None;
        }
        let levels: Arc<Levels> = Arc::new(levels);
        let width = size.0 / columns as i64;
        let height = size.1 / rows as i64;
        let cell = || TableCell {
            text: Some(TextBody {
                paragraphs: vec![Paragraph::new_at(0, &levels)],
                levels: Some(levels.clone()),
                ..TextBody::default()
            }),
            ..TableCell::default()
        };
        let mut table = Table {
            columns: vec![width; columns],
            rows: (0..rows)
                .map(|_| TableRow {
                    height,
                    cells: (0..columns).map(|_| cell()).collect(),
                    origin: None,
                })
                .collect(),
            flags: TableFlags {
                first_row: true,
                band_row: true,
                ..TableFlags::default()
            },
            style: Some(Arc::new(style)),
            style_id: Some(DEFAULT_STYLE_ID.to_owned()),
            base_levels: Some(levels),
            column_origin: Vec::new(),
            source: None,
            styles: Default::default(),
        };
        table.column_origin = vec![None; columns];
        table.restyle();
        Some(table)
    }
}

/// A shape holding a new table, centred on a slide of `slide` size.
pub fn new_table_shape(table: Table, slide: (i64, i64)) -> Shape {
    let (width, height) = table.size();
    let frame = Frame::new((slide.0 - width) / 2, (slide.1 - height) / 2, width, height);
    let mut shape = Shape::new(frame, Geometry::Rect, Role::Table);
    shape.table = Some(table);
    shape
}

/// Rectangles after rows (`axis` 0) or columns (1) `from..to` are gone.
fn shrink(rects: Vec<Rect>, axis: usize, from: usize, to: usize) -> Vec<Rect> {
    let gone = to - from;
    let map = |x: usize| {
        if x <= from {
            x
        } else if x >= to {
            x - gone
        } else {
            from
        }
    };
    rects
        .into_iter()
        .filter_map(|mut rect| {
            let (lo, hi) = rect[axis];
            let (lo, hi) = (map(lo), map(hi));
            if hi <= lo {
                return None;
            }
            rect[axis] = (lo, hi);
            Some(rect)
        })
        .collect()
}

/// The look of an end mark, without where it was read from.
fn clean_end(end: &crate::Run) -> crate::Run {
    crate::Run {
        text: String::new(),
        source: None,
        ..end.clone()
    }
}

/// Move a cell's text to the look its position gives: runs that follow
/// what the cell inherits follow its change.
fn restyle_text(body: &mut TextBody, base: &Levels, look: &CellStyle) {
    let old = body.level_looks();
    let mut levels = base.clone();
    for level in &mut levels {
        if let Some(bold) = look.bold {
            level.bold = bold;
        }
        if let Some(italic) = look.italic {
            level.italic = italic;
        }
        if let Some(color) = look.color {
            level.color = Some(color);
        }
    }
    if *old == levels {
        return;
    }
    for paragraph in &mut body.paragraphs {
        let level = usize::from(paragraph.level.min(8));
        let (was, now) = (&old[level], &levels[level]);
        let ends = std::iter::once(&mut paragraph.end);
        for run in paragraph.runs.iter_mut().chain(ends) {
            let own = run.source.clone();
            let own = own.as_deref();
            if own.map_or(run.bold == was.bold, |s| !s.own_bold) {
                run.bold = now.bold;
            }
            if own.map_or(run.italic == was.italic, |s| !s.own_italic) {
                run.italic = now.italic;
            }
            if own.map_or(run.color == was.color, |s| !s.own_color) {
                run.color = now.color;
            }
        }
    }
    body.levels = Some(Arc::new(levels));
}

/// Give a table shape the size its columns and rows add up to, keeping its
/// top left corner.
pub fn fit_frame(shape: &mut Shape) {
    if let Some(table) = &shape.table {
        let (width, height) = table.size();
        shape.frame.width = width;
        shape.frame.height = height;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style() -> TableStyle {
        TableStyle::medium_style_2([0x44, 0x72, 0xC4, 0xff], [0xff; 4], [0, 0, 0, 0xff])
    }

    fn table(rows: usize, cols: usize) -> Table {
        let look = SlideLook::default();
        Table::new_table(
            rows,
            cols,
            (cols as i64 * 1_000_000, rows as i64 * 400_000),
            style(),
            &look,
        )
        .expect("a table")
    }

    fn type_in(table: &mut Table, at: (usize, usize), text: &str) {
        let cell = table.cell_mut(at).expect("cell");
        let body = cell.text.as_mut().expect("body");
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
    fn a_new_table_has_the_styles_header_and_bands() {
        let t = table(4, 3);
        assert_eq!((t.rows.len(), t.columns.len()), (4, 3));
        let header = t.cell((0, 0)).unwrap();
        assert_eq!(header.fill, Some(Fill::Solid([0x44, 0x72, 0xC4, 0xff])));
        let first_band = t.cell((1, 0)).unwrap().fill.clone();
        let second_band = t.cell((2, 0)).unwrap().fill.clone();
        assert_ne!(first_band, second_band);
        // The header's text is bold and light.
        let levels = header.text.as_ref().unwrap().level_looks();
        assert!(levels[0].bold);
        assert_eq!(levels[0].color, Some([0xff; 4]));
        assert!(Table::new_table(76, 2, (1, 1), style(), &SlideLook::default()).is_none());
        assert!(Table::new_table(0, 2, (1, 1), style(), &SlideLook::default()).is_none());
    }

    #[test]
    fn inserting_a_row_above_the_header_moves_the_header_look_and_bands() {
        let mut t = table(3, 2);
        let band1 = t.cell((1, 0)).unwrap().fill.clone();
        let band2 = t.cell((2, 0)).unwrap().fill.clone();
        assert!(t.insert_row(0, 0));
        assert_eq!(t.rows.len(), 4);
        // The new first row is the header, the old header is a body row now.
        assert_eq!(
            t.cell((0, 0)).unwrap().fill,
            Some(Fill::Solid([0x44, 0x72, 0xC4, 0xff]))
        );
        assert_eq!(t.cell((1, 0)).unwrap().fill, band1);
        assert_eq!(t.cell((2, 0)).unwrap().fill, band2);
        assert!(!t.cell((1, 0)).unwrap().text.as_ref().unwrap().level_looks()[0].bold);
        assert!(t.cell((0, 0)).unwrap().text.as_ref().unwrap().level_looks()[0].bold);
        assert_eq!(t.rows[0].origin, None);
        assert!(!t.insert_row(5, 0));
    }

    #[test]
    fn rows_and_columns_come_and_go_with_their_merges() {
        let mut t = table(3, 3);
        type_in(&mut t, (1, 1), "x");
        assert!(t.merge(CellRange::new((0, 0), (1, 1))));
        assert_eq!(t.cell((0, 0)).unwrap().span, (2, 2));
        assert!(t.cell((1, 1)).unwrap().merged);
        assert_eq!(text(&t, (0, 0)), "x");
        assert_eq!(text(&t, (1, 1)), "");
        // A row through the merge widens it; one below leaves it be.
        assert!(t.insert_row(1, 1));
        assert_eq!(t.cell((0, 0)).unwrap().span, (2, 3));
        assert!(t.delete_rows(1, 1));
        assert_eq!(t.cell((0, 0)).unwrap().span, (2, 2));
        assert!(t.insert_column(2, 1));
        assert_eq!(t.columns.len(), 4);
        assert_eq!(t.cell((0, 0)).unwrap().span, (2, 2));
        assert!(t.insert_column(1, 1));
        assert_eq!(t.cell((0, 0)).unwrap().span, (3, 2));
        assert!(t.delete_columns(1, 1));
        assert_eq!(t.cell((0, 0)).unwrap().span, (2, 2));
        // Deleting everything is for the caller to do.
        assert!(!t.delete_rows(0, 2));
        assert!(t.delete_rows(0, 1));
        assert_eq!(t.rows.len(), 1);
        assert!(t.cells_are_consistent());
    }

    #[test]
    fn a_split_gives_the_cells_back_and_a_merge_widens_the_range() {
        let mut t = table(3, 3);
        assert!(t.merge(CellRange::new((0, 0), (0, 1))));
        assert!(!t.split((2, 2)));
        // A range touching the merged cell takes all of it.
        let widened = t.widen(CellRange::new((0, 1), (1, 1)));
        assert_eq!(widened, CellRange::new((0, 0), (1, 1)));
        assert!(t.merge(widened));
        assert_eq!(t.cell((0, 0)).unwrap().span, (2, 2));
        assert!(t.split((1, 1)));
        assert!(
            t.rows
                .iter()
                .flat_map(|r| &r.cells)
                .all(|c| !c.merged && c.span == (1, 1))
        );
        assert!(!t.merge(CellRange::new((1, 1), (1, 1))));
    }

    #[test]
    fn a_cell_fill_survives_restyling_and_can_be_given_back() {
        let mut t = table(3, 2);
        let own = Some(Some(Fill::Solid([1, 2, 3, 0xff])));
        assert!(t.set_fill(CellRange::new((2, 0), (2, 0)), own));
        assert!(t.insert_row(0, 0));
        // It moved down with its row.
        assert_eq!(
            t.cell((3, 0)).unwrap().fill,
            Some(Fill::Solid([1, 2, 3, 0xff]))
        );
        assert!(t.set_fill(CellRange::new((3, 0), (3, 0)), Some(None)));
        assert_eq!(t.cell((3, 0)).unwrap().fill, None);
        assert!(t.set_fill(CellRange::new((3, 0), (3, 0)), None));
        assert!(t.cell((3, 0)).unwrap().fill.is_some());
        assert!(!t.set_fill(CellRange::new((3, 0), (3, 0)), None));
    }

    #[test]
    fn sizes_are_distributed_evenly() {
        let mut t = table(3, 3);
        t.rows[0].height = 100;
        t.rows[1].height = 200;
        t.rows[2].height = 301;
        assert!(t.distribute_rows(0, 2));
        let heights: Vec<i64> = t.rows.iter().map(|r| r.height).collect();
        assert_eq!(heights.iter().sum::<i64>(), 601);
        assert!(heights.iter().max().unwrap() - heights.iter().min().unwrap() <= 1);
        assert!(!t.distribute_rows(1, 1));
        t.columns = vec![10, 20, 60];
        assert!(t.distribute_columns(0, 1));
        assert_eq!(t.columns, vec![15, 15, 60]);
    }

    impl Table {
        fn cells_are_consistent(&self) -> bool {
            self.rows
                .iter()
                .all(|row| row.cells.len() == self.columns.len())
        }
    }
}
