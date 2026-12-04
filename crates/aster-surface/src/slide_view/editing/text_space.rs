//! Where text is: the rectangle its positions are counted from and the turn
//! of its text space onto the page (text that runs down the page, in a
//! shape or a table cell), the piece of a paragraph a position is in when
//! the text flows through columns, and the arrow keys that follow the
//! screen.
//!
//! The layout of a text body is in text space (see `slide_view::turned`):
//! lines run to the right and stack downwards, positions are physical pixels
//! from the top left of the shape's frame (or of the cell). A paragraph that
//! flows through several columns is one [`LaidPara`] for each column it is
//! in; they are in the order of the text.

use aster_slides::TextDirection;
use vello_cpu::kurbo::{Affine, Point, Rect};

use super::{CaretMove, LaidPara, SlideView, shapes, tables};
use crate::slide_view::turned;

/// The piece of paragraph `index` that a caret at `offset` is in: the last
/// whose first line starts at or before it (a caret where a line breaks is
/// at the start of the next line, as `Paragraph::line_of` has it). Returns
/// its position in `paras`.
pub(in crate::slide_view) fn piece_of(
    paras: &[LaidPara],
    index: usize,
    offset: usize,
) -> Option<usize> {
    let mut found = None;
    for (at, para) in paras.iter().enumerate().filter(|(_, p)| p.index == index) {
        let starts = para
            .laid
            .as_ref()
            .map_or(0, |laid| laid.line_start_offset(0));
        if found.is_none() || starts <= offset {
            found = Some(at);
        }
    }
    found
}

/// The piece of text nearest to a point of text space, counted from the
/// rectangle the positions are counted from. Without columns that is the
/// first paragraph that ends below the point, or the last; with columns
/// the piece whose column and rows the point is nearest to (the later one
/// when two are equally near).
pub(in crate::slide_view) fn piece_at(paras: &[LaidPara], x: f64, y: f64) -> Option<usize> {
    if paras.is_empty() {
        return None;
    }
    if paras.iter().all(|p| p.column == 0) {
        return Some(
            paras
                .iter()
                .position(|p| y < p.y + p.height)
                .unwrap_or(paras.len() - 1),
        );
    }
    let gap = |at: f64, from: f64, to: f64| {
        if at < from {
            from - at
        } else if at > to {
            at - to
        } else {
            0.0
        }
    };
    let mut best: Option<(usize, f64)> = None;
    for (at, p) in paras.iter().enumerate() {
        let dx = gap(x, p.col_x, p.col_x + p.col_width);
        let dy = gap(y, p.y, p.y + p.height);
        // The column counts first: a point in a column belongs to it.
        let distance = dx * 1.0e6 + dy;
        if best.is_none_or(|(_, d)| distance <= d) {
            best = Some((at, distance));
        }
    }
    best.map(|(at, _)| at)
}

/// The bounding box of a rectangle through a transform.
pub(in crate::slide_view) fn bounds(transform: Affine, rect: Rect) -> Rect {
    let corners = [
        transform * Point::new(rect.x0, rect.y0),
        transform * Point::new(rect.x1, rect.y0),
        transform * Point::new(rect.x0, rect.y1),
        transform * Point::new(rect.x1, rect.y1),
    ];
    let mut out = Rect::from_points(corners[0], corners[0]);
    for corner in &corners[1..] {
        out = out.union_pt(*corner);
    }
    out
}

impl SlideView {
    /// Which way the text of a shape, or of a cell of a table, runs.
    pub(in crate::slide_view) fn text_direction_of(
        &self,
        shape: usize,
        cell: Option<(usize, usize)>,
    ) -> TextDirection {
        let Some(found) = self
            .presentation
            .slides
            .get(self.current)
            .and_then(|slide| slide.shapes.get(shape))
        else {
            return TextDirection::Horizontal;
        };
        match cell {
            None => found
                .text
                .as_ref()
                .map_or(TextDirection::Horizontal, |body| body.direction),
            Some(at) => found
                .table
                .as_ref()
                .and_then(|table| table.cell(table.merge_origin(at)))
                .map_or(TextDirection::Horizontal, |cell| {
                    cell.direction.text_direction()
                }),
        }
    }

    /// The rectangle (on the page, before the shape's rotation) the text's
    /// positions are counted from, and the transform of text space onto the
    /// page: the shape's own turn and rotation, and for a cell the way its
    /// text runs about the middle of the cell.
    pub(in crate::slide_view) fn text_space(
        &mut self,
        shape: usize,
        cell: Option<(usize, usize)>,
    ) -> Option<(Rect, Affine)> {
        let presentation = self.presentation.clone();
        let found = presentation.slides.get(self.current)?.shapes.get(shape)?;
        let (frame, _) = self.placed(found);
        let base = shapes::text_transform(found, frame);
        let Some(at) = cell else {
            return Some((frame, base));
        };
        let rect = tables::inside(frame, self.cell_rect(shape, at)?);
        let direction = self.text_direction_of(shape, cell);
        let middle = rect.center();
        Some((rect, base * turned::turn(direction, (middle.x, middle.y))))
    }

    /// An arrow key as a move of the caret. In text that runs down the page
    /// the arrow keys follow the screen, not the order of the text: Down is
    /// the next character, Up the previous, and Left and Right go to the
    /// line over on that side. For horizontal text this is the identity.
    pub(in crate::slide_view) fn arrow_for_screen(
        direction: TextDirection,
        key: CaretMove,
    ) -> CaretMove {
        if !direction.is_vertical() {
            return key;
        }
        let screen = match key {
            CaretMove::Left => (-1.0, 0.0),
            CaretMove::Right => (1.0, 0.0),
            CaretMove::Up => (0.0, -1.0),
            CaretMove::Down => (0.0, 1.0),
            other => return other,
        };
        match turned::arrow_in_text_space(direction, screen) {
            (1, 0) => CaretMove::Right,
            (-1, 0) => CaretMove::Left,
            (0, 1) => CaretMove::Down,
            (0, -1) => CaretMove::Up,
            _ => key,
        }
    }
}
