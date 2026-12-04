//! A table's cells placed in its frame, their text laid out, and the rows
//! grown to fit it as PowerPoint does.
//!
//! A cell whose text runs down the page (`vert` of `a:tcPr`, see
//! [`aster_slides::CellDirection`]) is laid out in text space like a shape's
//! body (see `flow` and `turned`): in a rectangle whose width is the cell's
//! height and whose height is the cell's width, turned about the middle of
//! the cell. The length of its lines is the height of the row, so the row is
//! made as high as the longest line needs (no line is wrapped to make room;
//! the longest line is measured without wrapping, never more than
//! [`LONGEST_LINE`] EMU). A cell of several rows does not make any of its
//! rows higher. The sides of a cell's margins stay on the sides of the cell
//! whatever way the text runs.

use aster_slides::{Table, TextBody, TextDirection};
use aster_text::{Paragraph, Shaper};
use vello_cpu::kurbo::{Affine, Rect};

use super::flow::{self, Layout, Placed};
use super::turned;
use super::{LaidCell, lay_out_text};

/// The most a line of turned text asks its row to be, EMU: about three
/// slide heights.
const LONGEST_LINE: f64 = 20_000_000.0;

/// The layout of a cell's text in a rectangle `width` by `height` pixels
/// (the cell's), from the cell's top-left: for a turned cell, in text space
/// centred on the cell's middle (the caller turns it with
/// [`cell_turn`]).
pub(super) fn lay_out_cell_text(
    shaper: &mut Shaper,
    body: &TextBody,
    direction: TextDirection,
    (width, height): (f64, f64),
    px_per_emu: f64,
) -> (Vec<(f64, f64, Paragraph)>, Vec<super::LaidPara>) {
    let insets = turned::local_insets(
        direction,
        body.insets.map(|inset| inset as f64 * px_per_emu),
    );
    let (laid_w, laid_h) = if direction.is_vertical() {
        (height, width)
    } else {
        (width, height)
    };
    let layout = Layout {
        body,
        direction,
        width: laid_w,
        height: laid_h,
        insets,
        wrap: body.wrap,
        px_per_emu,
    };
    let (mut texts, mut paras) = lay_out_text(shaper, &layout);
    let (dx, dy) = ((width - laid_w) / 2.0, (height - laid_h) / 2.0);
    if dx != 0.0 || dy != 0.0 {
        for (x, y, _) in &mut texts {
            *x += dx;
            *y += dy;
        }
        for para in &mut paras {
            para.x += dx;
            para.y += dy;
            para.col_x += dx;
        }
    }
    (texts, paras)
}

/// The turn of a cell's text space about the middle of a rectangle of the
/// cell's size at the origin.
pub(super) fn cell_turn(direction: TextDirection, (width, height): (f64, f64)) -> Affine {
    turned::turn(direction, (width / 2.0, height / 2.0))
}

/// A table's cells placed in its frame (physical pixels from the frame's
/// top-left), rows grown to fit their text as PowerPoint does. Returns the
/// cells and the lines between columns and rows.
pub(super) fn lay_out_table(
    shaper: &mut Shaper,
    table: &Table,
    px_per_emu: f64,
) -> (Vec<LaidCell>, Vec<f64>, Vec<f64>) {
    let mut xs = vec![0.0];
    for width in &table.columns {
        xs.push(xs.last().copied().unwrap_or(0.0) + *width as f64 * px_per_emu);
    }
    let cols = table.columns.len();
    let width_of = |c: usize, span: u32| {
        let end = (c + span.max(1) as usize).min(cols);
        xs[end] - xs[c.min(cols)]
    };
    // Lay out every shown cell's text at its width first, to know how tall
    // each row must be. (A turned cell is only measured here.)
    let mut texts: Vec<Vec<Option<Placed>>> = Vec::new();
    let mut heights: Vec<f64> = Vec::new();
    for row in &table.rows {
        let mut row_texts = Vec::with_capacity(row.cells.len());
        let mut height = row.height as f64 * px_per_emu;
        for (c, cell) in row.cells.iter().enumerate().take(cols) {
            let laid = match (&cell.text, cell.merged) {
                (Some(body), false) => {
                    let direction = cell.direction.text_direction();
                    if direction.is_vertical() {
                        if cell.span.1 <= 1 {
                            let needed = turned_length(shaper, body, direction, px_per_emu);
                            height = height.max(needed);
                        }
                        None
                    } else {
                        let layout = Layout::horizontal(
                            body,
                            width_of(c, cell.span.0),
                            f64::INFINITY,
                            px_per_emu,
                        );
                        let placed = flow::lay_out(shaper, &layout);
                        if cell.span.1 <= 1 {
                            let insets = (body.insets[1] + body.insets[3]) as f64 * px_per_emu;
                            height = height.max(placed.used + insets);
                        }
                        Some(placed)
                    }
                }
                _ => None,
            };
            row_texts.push(laid);
        }
        texts.push(row_texts);
        heights.push(height);
    }
    let mut ys = vec![0.0];
    for height in &heights {
        ys.push(ys.last().copied().unwrap_or(0.0) + height);
    }
    let rows = table.rows.len();
    let mut out = Vec::new();
    for (r, (row, row_texts)) in table.rows.iter().zip(texts).enumerate() {
        for (c, (cell, laid)) in row.cells.iter().zip(row_texts).enumerate().take(cols) {
            if cell.merged {
                continue;
            }
            let x1 = xs[(c + cell.span.0.max(1) as usize).min(cols)];
            let y1 = ys[(r + cell.span.1.max(1) as usize).min(rows)];
            let rect = Rect::new(xs[c], ys[r], x1, y1);
            let direction = cell.direction.text_direction();
            let texts = match (laid, &cell.text) {
                (Some(placed), Some(body)) => {
                    let layout = Layout::horizontal(body, rect.width(), rect.height(), px_per_emu);
                    let shift = super::anchor_shift(&layout, placed.used);
                    let mut items = placed.out;
                    if shift != 0.0 {
                        for (_, y, _) in &mut items {
                            *y += shift;
                        }
                    }
                    items
                }
                (None, Some(body)) if direction.is_vertical() => {
                    lay_out_cell_text(
                        shaper,
                        body,
                        direction,
                        (rect.width(), rect.height()),
                        px_per_emu,
                    )
                    .0
                }
                _ => Vec::new(),
            };
            out.push(LaidCell {
                at: (r, c),
                rect,
                fill: cell.fill.clone(),
                diagonals: cell.diagonals,
                texts,
                direction,
            });
        }
    }
    (out, xs, ys)
}

/// The height a row needs for the longest line of a turned cell: the line
/// laid out without wrapping, and the margins that are along it (the cell's
/// top and bottom).
fn turned_length(
    shaper: &mut Shaper,
    body: &TextBody,
    direction: TextDirection,
    px_per_emu: f64,
) -> f64 {
    let insets = turned::local_insets(
        direction,
        body.insets.map(|inset| inset as f64 * px_per_emu),
    );
    let layout = Layout {
        body,
        direction,
        width: f64::INFINITY,
        height: f64::INFINITY,
        insets,
        wrap: false,
        px_per_emu,
    };
    let shapes = flow::shape(shaper, &layout);
    (shapes.longest + insets[0] + insets[2]).min(LONGEST_LINE * px_per_emu)
}
