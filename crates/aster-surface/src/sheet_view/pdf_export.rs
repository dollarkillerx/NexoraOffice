//! A sheet as a PDF: the used range (or the print area) cut into pages, each
//! drawn as the grid shows it.
//!
//! Everything is laid out in the grid's own units (logical pixels at scale 1,
//! the same text sizes, column widths and wrapping as on screen) and drawn
//! under one transform that turns them into points (`0.75 × zoom`), so a cell
//! breaks its lines where it does on screen. Text is real text: glyphs of the
//! embedded fonts with their characters, so it can be searched and copied.
//! Fills, borders and grid lines are paths; pictures and charts are images (a
//! chart is drawn at twice the resolution of the screen).
//!
//! Pages go down the sheet first, then over, as Excel orders them. A column
//! wider than the page, or a row taller than it, is cut by the page's edge.
//!
//! Not done: icon sets of conditional formats, conditional formats that need
//! a formula (there is no formula engine here), several print areas on one
//! page, headers and footers other than the page number, the file's own
//! margins and paper size.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use aster_sheets::cond::NoEngine;
use aster_sheets::{
    CellRange, CellRef, DisplayKind, HAlign, Line, LineStyle, MAX_COLUMNS, MAX_ROWS, Picture,
    Placement, Sheet, VAlign, Workbook,
};
use aster_text::{Align, Paragraph};
use krilla::geom::{Size, Transform};
use krilla::image::Image;
use krilla::metadata::Metadata;
use krilla::page::PageSettings;
use krilla::paint::FillRule;
use krilla::surface::Surface;
use krilla::{Document, SerializeSettings};
use vello_cpu::kurbo::Rect;

use super::{ChartWords, PAD, SheetView, lay_out, readable_line, ui_text};
use crate::chart_draw::{self, ChartStyle, ChartTexts};
use crate::pdf_common::{Fonts, clusters, draw_runs, fill, image, path};
use crate::text_surface::Rgba8;

/// A sheet is refused above this many pages: nobody means to print them.
pub const MAX_PAGES: usize = 1000;

/// Points per logical pixel at 100%.
const PT_PER_PX: f64 = 0.75;
/// The smallest zoom fitting goes to.
pub(super) const MIN_ZOOM: f64 = 0.1;
/// Footer text size, points.
const FOOTER_POINTS: f32 = 9.0;
/// Charts are drawn at this many times the screen's resolution.
const CHART_RESOLUTION: f64 = 2.0;
/// Grid lines on paper are darker than on the screen.
const PRINT_GRID: Rgba8 = [0xb4, 0xb4, 0xb4, 0xff];

/// How big the sheet prints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PdfScale {
    /// A percentage of the sheet's own size.
    Percent(u32),
    /// As wide as the page's text, when that is smaller (never enlarged).
    FitWidth,
    /// Wide and tall enough to be on one page, when that is smaller.
    FitPage,
}

#[derive(Clone, Debug)]
pub struct SheetPdfOptions {
    /// The paper in portrait, points; `landscape` turns it.
    pub page_width_pt: f32,
    pub page_height_pt: f32,
    pub landscape: bool,
    pub margin_pt: f32,
    pub scale: PdfScale,
    /// Grid lines are printed.
    pub grid_lines: bool,
    /// The first row of the range is repeated at the top of each page.
    pub repeat_title_row: bool,
    /// The footer with `{page}` and `{pages}`; empty for none.
    pub footer: String,
    pub chart_words: ChartWords,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SheetPdfError {
    /// The sheet has nothing to print.
    Nothing,
    /// More pages than [`MAX_PAGES`] (the number is how many were needed, at
    /// least).
    TooManyPages(usize),
    /// Not a worksheet, or no such sheet.
    NotASheet,
    /// The PDF writer failed.
    Write(String),
}

/// The areas of `sheet` that print: its print areas, or else the cells in
/// use and the pictures over them.
pub fn print_ranges(sheet: &Sheet) -> Vec<CellRange> {
    if !sheet.print_area.is_empty() {
        return sheet.print_area.clone();
    }
    let mut last_col = 0;
    let mut last_row = 0;
    let mut any = false;
    if let Some(used) = sheet.used_range() {
        last_col = used.last.col;
        last_row = used.last.row;
        any = true;
    }
    for picture in &sheet.pictures {
        let (_, _, x1, y1) = picture_box(sheet, picture);
        if x1 > 0.0 || y1 > 0.0 {
            last_col = last_col.max(sheet.columns.index_at((x1 - 0.5).max(0.0)));
            last_row = last_row.max(sheet.row_sizes.index_at((y1 - 0.5).max(0.0)));
            any = true;
        }
    }
    if !any {
        return Vec::new();
    }
    vec![CellRange::new(
        CellRef::new(0, 0),
        CellRef::new(last_row.min(MAX_ROWS - 1), last_col.min(MAX_COLUMNS - 1)),
    )]
}

/// A picture's place on the sheet, logical pixels from the sheet's corner:
/// left, top, right, bottom.
fn picture_box(sheet: &Sheet, picture: &Picture) -> (f64, f64, f64, f64) {
    let at = |cell: CellRef, dx: f64, dy: f64| {
        (
            sheet.columns.offset(cell.col) + dx,
            sheet.row_sizes.offset(cell.row) + dy,
        )
    };
    match picture.placement {
        Placement::TwoCell { from, to } => {
            let (x0, y0) = at(from.cell, from.dx, from.dy);
            let (x1, y1) = at(to.cell, to.dx, to.dy);
            (x0, y0, x1.max(x0), y1.max(y0))
        }
        Placement::OneCell {
            from,
            width,
            height,
        } => {
            let (x0, y0) = at(from.cell, from.dx, from.dy);
            (x0, y0, x0 + width, y0 + height)
        }
        Placement::Absolute {
            x,
            y,
            width,
            height,
        } => (x, y, x + width, y + height),
    }
}

/// Lines `first..=last` of an axis cut into runs that each fit in `room`
/// (a line larger than `room` has a run to itself).
fn cut(sizes: impl Fn(u32) -> f64, first: u32, last: u32, rooms: &[f64]) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let mut start = first;
    let mut used = 0.0;
    let room = |at: usize| rooms[at.min(rooms.len() - 1)];
    for line in first..=last {
        let size = sizes(line);
        if line > start && used + size > room(out.len()) + 0.01 {
            out.push((start, line - 1));
            start = line;
            used = 0.0;
        }
        used += size;
    }
    out.push((start, last));
    out
}

pub(super) struct Page {
    rows: (u32, u32),
    cols: (u32, u32),
    /// The first row is the repeated title row.
    title: Option<u32>,
}

/// The pages of `range`, down first, and the zoom they print at.
pub(super) fn paginate(
    sheet: &Sheet,
    range: CellRange,
    options: &SheetPdfOptions,
) -> Result<(Vec<Page>, f64), SheetPdfError> {
    let (width_pt, height_pt) = if options.landscape {
        (options.page_height_pt, options.page_width_pt)
    } else {
        (options.page_width_pt, options.page_height_pt)
    };
    let text_w = f64::from(width_pt - 2.0 * options.margin_pt);
    let text_h = f64::from(height_pt - 2.0 * options.margin_pt);
    if text_w < 20.0 || text_h < 20.0 {
        return Err(SheetPdfError::Write("the margins leave no room".into()));
    }
    let (first, last) = (range.first, range.last);
    let total_w = sheet.columns.offset(last.col + 1) - sheet.columns.offset(first.col);
    let total_h = sheet.row_sizes.offset(last.row + 1) - sheet.row_sizes.offset(first.row);
    let zoom = match options.scale {
        PdfScale::Percent(percent) => f64::from(percent.clamp(10, 400)) / 100.0,
        PdfScale::FitWidth => (text_w / (total_w * PT_PER_PX).max(1.0)).min(1.0),
        PdfScale::FitPage => (text_w / (total_w * PT_PER_PX).max(1.0))
            .min(text_h / (total_h * PT_PER_PX).max(1.0))
            .min(1.0),
    }
    .max(MIN_ZOOM);
    let room_w = text_w / (PT_PER_PX * zoom);
    let room_h = text_h / (PT_PER_PX * zoom);
    let title = options.repeat_title_row.then_some(first.row);
    let title_h = title.map_or(0.0, |row| sheet.row_sizes.size(row));
    let columns = cut(
        |col| sheet.columns.size(col),
        first.col,
        last.col,
        &[room_w],
    );
    // The first page of a column has the title row among its rows; the
    // later ones repeat it above theirs.
    let rows = cut(
        |row| sheet.row_sizes.size(row),
        first.row,
        last.row,
        &[room_h, (room_h - title_h).max(1.0)],
    );
    if rows.len().saturating_mul(columns.len()) > MAX_PAGES {
        return Err(SheetPdfError::TooManyPages(rows.len() * columns.len()));
    }
    let mut pages = Vec::new();
    for &cols in &columns {
        for (index, &rows) in rows.iter().enumerate() {
            pages.push(Page {
                rows,
                cols,
                title: title.filter(|_| index > 0),
            });
        }
    }
    Ok((pages, zoom))
}

/// Write the glyphs and lines of a laid-out text whose top left corner is
/// at `(x, y)`.
fn draw_paragraph(
    surface: &mut Surface<'_>,
    fonts: &mut Fonts,
    paragraph: &Paragraph,
    x: f64,
    y: f64,
) {
    let ranges: Vec<Range<usize>> = paragraph.line_ranges();
    for (line, range) in paragraph.lines().iter().zip(ranges) {
        let middle = line.top + line.height / 2.0;
        let runs = paragraph.draw_runs(middle, middle);
        let clusters = clusters(paragraph, &runs, middle, range);
        draw_runs(surface, fonts, paragraph.text(), &runs, &clusters, x, y);
        for decoration in paragraph.decorations(middle, middle, 0.5) {
            let rect = Rect::new(
                x + f64::from(decoration.x0),
                y + f64::from(decoration.y),
                x + f64::from(decoration.x1),
                y + f64::from(decoration.y + decoration.thickness),
            );
            if let Some(shape) = path(&rect) {
                surface.set_fill(Some(fill(decoration.color)));
                surface.draw_path(&shape);
            }
        }
    }
}

fn fill_rect(surface: &mut Surface<'_>, rect: Rect, color: Rgba8) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    if let Some(shape) = path(&rect) {
        surface.set_stroke(None);
        surface.set_fill(Some(fill(color)));
        surface.draw_path(&shape);
    }
}

/// Clip to `rect` until the matching `surface.pop()`; false if there was no
/// path to clip to (nothing was pushed).
fn clip_to(surface: &mut Surface<'_>, rect: Rect) -> bool {
    match path(&rect) {
        Some(shape) => {
            surface.push_clip_path(&shape, &FillRule::NonZero);
            true
        }
        None => false,
    }
}

/// One side of a cell's border as filled bars, centred on the cell's edge.
fn draw_border(surface: &mut Surface<'_>, line: Line, side: Side, rect: Rect, paint: Rgba8) {
    let width = line.style.width();
    let horizontal = matches!(side, Side::Top | Side::Bottom);
    let at = match side {
        Side::Top => rect.y0,
        Side::Bottom => rect.y1,
        Side::Left => rect.x0,
        Side::Right => rect.x1,
    };
    let (from, to) = if horizontal {
        (rect.x0 - width / 2.0, rect.x1 + width / 2.0)
    } else {
        (rect.y0 - width / 2.0, rect.y1 + width / 2.0)
    };
    let bands: Vec<(f64, f64)> = if line.style == LineStyle::Double {
        vec![
            (at - width / 2.0, at - width / 6.0),
            (at + width / 6.0, at + width / 2.0),
        ]
    } else {
        vec![(at - width / 2.0, at + width / 2.0)]
    };
    let dashes = line.style.dashes();
    for (a, b) in bands {
        let mut segment = |p: f64, q: f64| {
            let bar = if horizontal {
                Rect::new(p, a, q, b)
            } else {
                Rect::new(a, p, b, q)
            };
            fill_rect(surface, bar, paint);
        };
        if dashes.is_empty() {
            segment(from, to);
            continue;
        }
        let mut p = from;
        let mut i = 0;
        while p < to {
            let length = dashes[i % dashes.len()];
            if i % 2 == 0 {
                segment(p, (p + length).min(to));
            }
            p += length.max(1.0);
            i += 1;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

/// What drawing the pages needs besides the view.
struct Painter<'a> {
    view: &'a mut SheetView,
    sheet: usize,
    fonts: Fonts,
    /// Pictures and charts as images, by the picture's index.
    images: HashMap<usize, Option<Image>>,
    options: &'a SheetPdfOptions,
}

impl Painter<'_> {
    /// One block of a page: rows `rows` of columns `cols`, whose top edge is
    /// `top` down the page and whose left edge is the page's left.
    fn block(
        &mut self,
        surface: &mut Surface<'_>,
        workbook: &Arc<Workbook>,
        rows: (u32, u32),
        cols: (u32, u32),
        top: f64,
        with_pictures: bool,
    ) {
        let sheet = &workbook.sheets[self.sheet];
        let x0 = sheet.columns.offset(cols.0);
        let y0 = sheet.row_sizes.offset(rows.0);
        let x_of = |col: u32| sheet.columns.offset(col) - x0;
        let y_of = |row: u32| sheet.row_sizes.offset(row) - y0 + top;
        let area = Rect::new(0.0, top, x_of(cols.1 + 1), y_of(rows.1 + 1));
        if area.width() <= 0.0 || area.height() <= 0.0 {
            return;
        }
        let view_range = CellRange::new(CellRef::new(rows.0, cols.0), CellRef::new(rows.1, cols.1));
        let clipped = clip_to(surface, area);

        // What conditional formats do to the cells here.
        self.view.effects.clear();
        if !sheet.cond_formats.is_empty() {
            let found = self
                .view
                .cond
                .effects(workbook, self.sheet, view_range, &mut NoEngine);
            self.view.effects = found.into_iter().collect();
        }
        let mut conditional: Vec<_> = self
            .view
            .effects
            .iter()
            .map(|(at, effect)| (*at, effect.clone()))
            .collect();
        conditional.sort_by_key(|(at, _)| *at);

        let merges: Vec<CellRange> = sheet
            .merges
            .iter()
            .filter(|merge| merge.intersects(&view_range))
            .copied()
            .collect();
        let rect_of = |range: CellRange| {
            Rect::new(
                x_of(range.first.col),
                y_of(range.first.row),
                x_of(range.last.col + 1),
                y_of(range.last.row + 1),
            )
        };

        if self.options.grid_lines {
            for col in cols.0..=cols.1 + 1 {
                if col > cols.0 && sheet.columns.size(col - 1) == 0.0 {
                    continue;
                }
                let x = x_of(col);
                fill_rect(
                    surface,
                    Rect::new(x - 0.5, area.y0, x + 0.5, area.y1),
                    PRINT_GRID,
                );
            }
            for row in rows.0..=rows.1 + 1 {
                if row > rows.0 && sheet.row_sizes.size(row - 1) == 0.0 {
                    continue;
                }
                let y = y_of(row);
                fill_rect(
                    surface,
                    Rect::new(area.x0, y - 0.5, area.x1, y + 0.5),
                    PRINT_GRID,
                );
            }
        }

        // Merged areas cover the lines inside them.
        for merge in &merges {
            let fill_color = workbook
                .style(sheet.style_at(merge.first))
                .fill
                .unwrap_or([0xff; 4]);
            if self.options.grid_lines || fill_color != [0xff; 4] {
                fill_rect(surface, rect_of(*merge), fill_color);
            }
        }
        // Cells with a fill or borders.
        let mut decorated: Vec<(CellRef, u32)> = Vec::new();
        if self.view.any_decorated {
            for row in rows.0..=rows.1 {
                if sheet.row_sizes.size(row) == 0.0 {
                    continue;
                }
                for col in cols.0..=cols.1 {
                    if sheet.columns.size(col) == 0.0 {
                        continue;
                    }
                    let at = CellRef::new(row, col);
                    let index = sheet.style_at(at);
                    if self
                        .view
                        .decorated
                        .get(index as usize)
                        .copied()
                        .unwrap_or(false)
                    {
                        decorated.push((at, index));
                    }
                }
            }
        }
        for &(at, index) in &decorated {
            if merges.iter().any(|merge| merge.contains(at)) {
                continue;
            }
            if let Some(color) = workbook.styles.get(index as usize).and_then(|st| st.fill) {
                fill_rect(surface, rect_of(CellRange::single(at)), color);
            }
        }
        for (at, effect) in &conditional {
            let Some(color) = effect.dxf.fill else {
                continue;
            };
            if sheet.columns.size(at.col) == 0.0 || sheet.row_sizes.size(at.row) == 0.0 {
                continue;
            }
            let area = match merges.iter().find(|merge| merge.contains(*at)) {
                Some(merge) if merge.first == *at => *merge,
                Some(_) => continue,
                None => CellRange::single(*at),
            };
            fill_rect(surface, rect_of(area), color);
        }
        for &(at, index) in &decorated {
            let Some(cell_style) = workbook.styles.get(index as usize) else {
                continue;
            };
            let borders = &cell_style.borders;
            if borders.is_empty() {
                continue;
            }
            let merge = merges.iter().find(|merge| merge.contains(at));
            let rect = rect_of(CellRange::single(at));
            let inner = |side: Side| {
                merge.is_some_and(|m| match side {
                    Side::Left => at.col > m.first.col,
                    Side::Right => at.col < m.last.col,
                    Side::Top => at.row > m.first.row,
                    Side::Bottom => at.row < m.last.row,
                })
            };
            for (side, border) in [
                (Side::Top, borders.top),
                (Side::Bottom, borders.bottom),
                (Side::Left, borders.left),
                (Side::Right, borders.right),
            ] {
                if let Some(border) = border
                    && !inner(side)
                {
                    let paint = readable_line(border.color, &self.view.style);
                    draw_border(surface, border, side, rect, paint);
                }
            }
        }
        // Conditional borders and data bars, under the text.
        for (at, effect) in &conditional {
            if sheet.columns.size(at.col) == 0.0 || sheet.row_sizes.size(at.row) == 0.0 {
                continue;
            }
            if merges
                .iter()
                .any(|merge| merge.contains(*at) && merge.first != *at)
            {
                continue;
            }
            let rect = rect_of(CellRange::single(*at));
            let borders = &effect.dxf.borders;
            for (side, border) in [
                (Side::Top, borders.top),
                (Side::Bottom, borders.bottom),
                (Side::Left, borders.left),
                (Side::Right, borders.right),
            ] {
                if let Some(border) = border {
                    let paint = readable_line(border.color, &self.view.style);
                    draw_border(surface, border, side, rect, paint);
                }
            }
            if let Some(bar) = effect.bar {
                let width = (rect.width() - 4.0) * f64::from(bar.fraction);
                if width >= 1.0 && rect.height() > 5.0 {
                    let mut shade = bar.color;
                    shade[3] = 0xc0;
                    fill_rect(
                        surface,
                        Rect::new(
                            rect.x0 + 2.0,
                            rect.y0 + 2.0,
                            rect.x0 + 2.0 + width,
                            rect.y1 - 2.0,
                        ),
                        shade,
                    );
                }
            }
        }

        // Cell texts: a merged area shows its top left cell.
        let mut texts: Vec<(CellRef, Rect)> = Vec::new();
        for (at, cell) in sheet.cells_in(view_range) {
            if cell.is_blank() || merges.iter().any(|merge| merge.contains(at)) {
                continue;
            }
            if sheet.columns.size(at.col) == 0.0 || sheet.row_sizes.size(at.row) == 0.0 {
                continue;
            }
            texts.push((at, rect_of(CellRange::single(at))));
        }
        for merge in &merges {
            if sheet.is_filled(merge.first) {
                texts.push((merge.first, rect_of(*merge)));
            }
        }
        for (at, rect) in texts {
            let Some(cell) = sheet.cell(at) else {
                continue;
            };
            let Some(laid) = self.view.laid(at, cell, rect.width()) else {
                continue;
            };
            let merged = merges.iter().any(|merge| merge.first == at);
            // Unwrapped text runs on over empty cells beside it.
            let mut room = rect;
            if !merged && !laid.wrap && laid.kind == DisplayKind::Text {
                match laid.align {
                    HAlign::Left => {
                        let stop = sheet
                            .next_in_row(at)
                            .map_or(cols.1 + 1, |next| next.col.min(cols.1 + 1));
                        room.x1 = x_of(stop).max(rect.x1);
                    }
                    HAlign::Right => {
                        let stop = sheet
                            .previous_in_row(at)
                            .map_or(cols.0, |previous| (previous.col + 1).max(cols.0));
                        room.x0 = x_of(stop).min(rect.x0);
                    }
                    HAlign::Center => {}
                }
            }
            let paragraph = &laid.paragraph;
            let (width, height) = (f64::from(paragraph.width()), f64::from(paragraph.height()));
            let y = match laid.valign {
                VAlign::Top => rect.y0 + 1.0,
                VAlign::Center => (rect.y0 + rect.y1 - height) / 2.0,
                VAlign::Bottom => (rect.y1 - height - 1.0).max(rect.y0),
            };
            let indent = laid.indent;
            // A number that does not fit shows as hashes, as it does on
            // screen.
            if laid.kind == DisplayKind::Number
                && !laid.wrap
                && width > rect.width() - 2.0 * PAD - indent
            {
                let hash = self.view.hashes();
                let each = f64::from(hash.width()).max(1.0);
                let count = ((rect.width() - 2.0 * PAD) / each).floor().max(1.0) as usize;
                let y = match laid.valign {
                    VAlign::Top => rect.y0 + 1.0,
                    VAlign::Center => (rect.y0 + rect.y1 - f64::from(hash.height())) / 2.0,
                    VAlign::Bottom => (rect.y1 - f64::from(hash.height()) - 1.0).max(rect.y0),
                };
                let start = rect.x1 - PAD - each * count as f64;
                let pushed = clip_to(surface, rect);
                for i in 0..count {
                    draw_paragraph(surface, &mut self.fonts, &hash, start + each * i as f64, y);
                }
                if pushed {
                    surface.pop();
                }
                continue;
            }
            let x = if laid.wrap {
                match laid.align {
                    HAlign::Right => rect.x0 + PAD,
                    _ => rect.x0 + PAD + indent,
                }
            } else {
                match laid.align {
                    HAlign::Left => rect.x0 + PAD + indent,
                    HAlign::Right => rect.x1 - PAD - indent - width,
                    HAlign::Center => (rect.x0 + rect.x1 - width) / 2.0,
                }
            };
            let fits = x >= room.x0
                && x + width <= room.x1 - PAD / 2.0
                && y >= rect.y0 - 0.5
                && y + height <= rect.y1 + 0.5;
            if fits {
                draw_paragraph(surface, &mut self.fonts, paragraph, x, y);
            } else {
                let pushed = clip_to(surface, Rect::new(room.x0, rect.y0, room.x1 - 1.0, rect.y1));
                draw_paragraph(surface, &mut self.fonts, paragraph, x, y);
                if pushed {
                    surface.pop();
                }
            }
        }

        // Pictures and charts float over the cells.
        if with_pictures {
            for (index, picture) in sheet.pictures.iter().enumerate() {
                let (px0, py0, px1, py1) = picture_box(sheet, picture);
                let rect = Rect::new(px0 - x0, py0 - y0 + top, px1 - x0, py1 - y0 + top);
                if rect.width() < 1.0 || rect.height() < 1.0 || rect.intersect(area).is_zero_area()
                {
                    continue;
                }
                let Some(picture_image) = self.picture_image(workbook, index, picture, rect) else {
                    continue;
                };
                if let Some(size) = Size::from_wh(rect.width() as f32, rect.height() as f32) {
                    surface
                        .push_transform(&Transform::from_translate(rect.x0 as f32, rect.y0 as f32));
                    surface.draw_image(picture_image, size);
                    surface.pop();
                }
            }
        }
        if clipped {
            surface.pop();
        }
    }

    /// The image of a picture or chart, made on first use.
    fn picture_image(
        &mut self,
        workbook: &Workbook,
        index: usize,
        picture: &Picture,
        rect: Rect,
    ) -> Option<Image> {
        if let Some(found) = self.images.get(&index) {
            return found.clone();
        }
        let made = if let Some(chart) = &picture.chart {
            let side = |length: f64| {
                (length * CHART_RESOLUTION)
                    .round()
                    .clamp(1.0, chart_draw::MAX_SIDE)
            };
            let size = (side(rect.width()) as u16, side(rect.height()) as u16);
            let drawn = workbook.resolve_chart(chart);
            let style = ChartStyle {
                background: self.view.style.background,
                text: self.view.style.text,
                label: self.view.style.header_text,
                grid: self.view.style.grid,
            };
            let words = &self.options.chart_words;
            let pixels = chart_draw::render_chart(
                &mut self.view.shaper,
                &mut self.view.chart_resources,
                &drawn,
                size,
                CHART_RESOLUTION as f32,
                &style,
                &ChartTexts {
                    series: &words.series,
                    title: &words.title,
                    not_shown: &words.not_shown,
                    increase: &words.increase,
                    decrease: &words.decrease,
                    total: &words.total,
                },
            );
            Some(image(&pixels))
        } else {
            picture
                .image
                .as_ref()
                .and_then(|bytes| self.view.images.get(bytes))
                .map(|pixmap| image(&pixmap))
        };
        self.images.insert(index, made.clone());
        made
    }
}

/// Make the PDF of `sheet_index` of `workbook`. Runs on any thread; it takes
/// as long as drawing every page.
pub fn export_sheet_pdf(
    workbook: Arc<Workbook>,
    sheet_index: usize,
    options: &SheetPdfOptions,
) -> Result<Vec<u8>, SheetPdfError> {
    let sheet = workbook
        .sheets
        .get(sheet_index)
        .filter(|sheet| sheet.kind == aster_sheets::SheetKind::Worksheet)
        .ok_or(SheetPdfError::NotASheet)?;
    let ranges = print_ranges(sheet);
    if ranges.is_empty() {
        return Err(SheetPdfError::Nothing);
    }
    let mut planned: Vec<(CellRange, Page, f64)> = Vec::new();
    for range in &ranges {
        let (pages, zoom) = paginate(sheet, *range, options)?;
        for page in pages {
            planned.push((*range, page, zoom));
        }
        if planned.len() > MAX_PAGES {
            return Err(SheetPdfError::TooManyPages(planned.len()));
        }
    }
    let title = sheet.name.clone();
    let mut view = SheetView::new(workbook.clone());
    view.sheet = sheet_index;
    let mut painter = Painter {
        view: &mut view,
        sheet: sheet_index,
        fonts: Fonts::default(),
        images: HashMap::new(),
        options,
    };
    let (width_pt, height_pt) = if options.landscape {
        (options.page_height_pt, options.page_width_pt)
    } else {
        (options.page_width_pt, options.page_height_pt)
    };
    let settings = SerializeSettings {
        compress_content_streams: true,
        enable_tagging: false,
        ..SerializeSettings::default()
    };
    let mut document = Document::new_with(settings);
    let pages = planned.len();
    for (number, (_, page, zoom)) in planned.iter().enumerate() {
        let settings = PageSettings::from_wh(width_pt, height_pt)
            .ok_or_else(|| SheetPdfError::Write("the page has no size".into()))?;
        let mut pdf_page = document.start_page_with(settings);
        let mut surface = pdf_page.surface();
        let k = (PT_PER_PX * zoom) as f32;
        surface.push_transform(&Transform::from_row(
            k,
            0.0,
            0.0,
            k,
            options.margin_pt,
            options.margin_pt,
        ));
        let mut top = 0.0;
        if let Some(title_row) = page.title {
            painter.block(
                &mut surface,
                &workbook,
                (title_row, title_row),
                page.cols,
                0.0,
                false,
            );
            top = workbook.sheets[sheet_index].row_sizes.size(title_row);
        }
        painter.block(&mut surface, &workbook, page.rows, page.cols, top, true);
        surface.pop();
        if !options.footer.is_empty() {
            let text = options
                .footer
                .replace("{page}", &(number + 1).to_string())
                .replace("{pages}", &pages.to_string());
            // In points: the footer's own transform.
            let size = FOOTER_POINTS;
            let paragraph = lay_out(
                &mut painter.view.shaper,
                &text,
                ui_text([0x59, 0x59, 0x59, 0xff], size),
                1.0,
                Align::Start,
                None,
            );
            let x = (f64::from(width_pt) - f64::from(paragraph.width())) / 2.0;
            let y = f64::from(height_pt)
                - f64::from(options.margin_pt) / 2.0
                - f64::from(paragraph.height()) / 2.0;
            draw_paragraph(&mut surface, &mut painter.fonts, &paragraph, x, y);
        }
        surface.finish();
        pdf_page.finish();
    }
    document.set_metadata(Metadata::new().creator("Aster Office".into()).title(title));
    document
        .finish()
        .map_err(|err| SheetPdfError::Write(format!("{err:?}")))
}
