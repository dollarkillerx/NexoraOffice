//! The selection frame of a picture or chart on the sheet, its eight
//! handles, the ghost shown while one is dragged, and finding what is
//! under a point.
//!
//! Everything here works in sheet space (logical pixels from the top left
//! of cell A1) and converts at the edge, so frozen panes and scrolling are
//! handled in one place: a point is looked up in the pane it is in, an
//! object is drawn in the pane its top left corner is fastened in. Nothing
//! walks the cells.

use std::sync::Arc;

use aster_sheets::object::{self, Grip, Rect as SheetRect};
use aster_sheets::{CellRef, Placement};
use vello_cpu::kurbo::{Rect, Stroke};

use super::{HEADER_HEIGHT, Pane, SheetView, color};

/// How far from a handle's centre still counts as on it, logical pixels.
pub const HANDLE_REACH: f64 = 6.0;
/// How far outside a thin object's frame still counts as on it.
pub const OBJECT_SLOP: f64 = 3.0;
/// Side of a drawn handle, logical pixels.
const HANDLE_SIZE: f64 = 8.0;

impl SheetView {
    /// Select the picture or chart at this index of the sheet's pictures,
    /// or none. The cell selection stays where it was.
    pub fn select_object(&mut self, index: Option<usize>) {
        if self.object != index {
            self.object = index;
            self.object_ghost = None;
            self.revision += 1;
        }
    }

    /// The pictures and charts of a sheet, to change. Only what is drawn
    /// from them is dropped (the charts' pixels); the laid-out texts of the
    /// cells stay, so moving a picture on a large sheet costs no layout.
    pub fn pictures_mut(&mut self, sheet: usize) -> Option<&mut Vec<aster_sheets::Picture>> {
        self.charts.clear();
        self.chart_pixels.clear();
        self.chart_pixel_bytes = 0;
        self.revision += 1;
        let book = Arc::make_mut(&mut self.workbook);
        book.sheets.get_mut(sheet).map(|s| &mut s.pictures)
    }

    /// The sheet's zoom as a factor (1.0 at 100 percent). Handles and the
    /// distance that still counts as on them keep their size on the screen,
    /// so in sheet space they shrink as the sheet is zoomed in.
    fn zoom_factor(&self) -> f64 {
        f64::from(self.zoom_percent()) / 100.0
    }

    /// The top left of the part of the sheet in view, sheet space.
    pub fn visible_origin(&self) -> (f64, f64) {
        let place = self.place();
        (place.scroll_x, place.scroll_y)
    }

    /// The selected picture or chart, if it still exists.
    pub fn selected_object(&self) -> Option<usize> {
        let index = self.object?;
        (index < self.sheet()?.pictures.len()).then_some(index)
    }

    /// Show (or stop showing) where a dragged object would land.
    pub fn set_object_ghost(&mut self, frame: Option<SheetRect>) {
        if self.object_ghost != frame {
            self.object_ghost = frame;
            self.revision += 1;
        }
    }

    /// A point of the window (physical pixels) in sheet space, or `None`
    /// over the headers.
    pub fn sheet_point(&self, x: f64, y: f64) -> Option<(f64, f64)> {
        let s = self.s();
        let (x, y) = (x / s, y / s);
        let header = self.header_width();
        if x < header || y < HEADER_HEIGHT {
            return None;
        }
        let place = self.place();
        let (frozen_w, frozen_h) = self.frozen_size();
        let scroll_x = if x < frozen_w { 0.0 } else { place.scroll_x };
        let scroll_y = if y < frozen_h { 0.0 } else { place.scroll_y };
        Some((x - header + scroll_x, y - HEADER_HEIGHT + scroll_y))
    }

    /// The frame of a picture in sheet space.
    pub fn object_frame(&self, index: usize) -> Option<SheetRect> {
        let sheet = self.sheet()?;
        let picture = sheet.pictures.get(index)?;
        Some(object::placement_rect(sheet, &picture.placement))
    }

    /// What is under a point (physical pixels): the handle or body of the
    /// selected object first, else the topmost object.
    pub fn object_hit(&self, x: f64, y: f64) -> Option<(usize, Grip)> {
        let sheet = self.sheet()?;
        if sheet.pictures.is_empty() {
            return None;
        }
        let (px, py) = self.sheet_point(x, y)?;
        if let Some(index) = self.selected_object()
            && let Some(frame) = self.object_frame(index)
            && let Some(grip) = object::grip_at(frame, px, py, HANDLE_REACH / self.zoom_factor())
        {
            return Some((index, grip));
        }
        object::object_at(sheet, px, py, OBJECT_SLOP / self.zoom_factor())
            .map(|index| (index, Grip::Body))
    }

    /// The size of the part of the sheet in view, sheet space: what a new
    /// picture is fitted into.
    pub fn visible_room(&self) -> (f64, f64) {
        let (w, h, _) = self.size();
        let s = self.s();
        (
            (f64::from(w) / s - self.header_width()).max(0.0),
            (f64::from(h) / s - HEADER_HEIGHT).max(0.0),
        )
    }

    /// Whether the cells of the sheet are scrolled so that a point of sheet
    /// space shows in the window.
    pub fn object_visible(&self, frame: SheetRect) -> bool {
        let place = self.place();
        let (w, h) = self.visible_room();
        frame.right() > place.scroll_x
            && frame.bottom() > place.scroll_y
            && frame.x < place.scroll_x + w
            && frame.y < place.scroll_y + h
    }

    /// Which pane an object belongs to, by the cell its top left corner is
    /// fastened in: (frozen rows, frozen columns).
    fn object_pane(&self, placement: &Placement) -> (bool, bool) {
        let Some(sheet) = self.sheet() else {
            return (false, false);
        };
        match placement {
            Placement::TwoCell { from, .. } | Placement::OneCell { from, .. } => (
                from.cell.row < sheet.frozen.0,
                from.cell.col < sheet.frozen.1,
            ),
            Placement::Absolute { .. } => (false, false),
        }
    }

    /// Draw the frame and handles of the selected object and the drag
    /// ghost, in the pane the object is in.
    pub(super) fn draw_object_chrome(&mut self, pane: &Pane, clip: Rect) {
        let Some(index) = self.selected_object() else {
            return;
        };
        let Some(sheet) = self.sheet() else {
            return;
        };
        let placement = sheet.pictures[index].placement;
        if self.object_pane(&placement) != (pane.frozen_rows, pane.frozen_cols) {
            return;
        }
        let Some(frame) = self.object_frame(index) else {
            return;
        };
        let ghost = self.object_ghost;
        let s = self.s();
        // What does not grow with the zoom: lines, dashes, handles.
        let fixed = f64::from(self.dpi);
        let zoom = self.zoom_factor();
        let to_px = |r: SheetRect| {
            let x0 = (pane.header_w + r.x - pane.scroll_x) * s;
            let y0 = (HEADER_HEIGHT + r.y - pane.scroll_y) * s;
            Rect::new(x0, y0, x0 + r.w * s, y0 + r.h * s)
        };
        let accent = self.style.accent;
        let line = fixed.round().max(1.0);
        let outline = to_px(frame);
        if outline.intersect(clip).is_zero_area() && ghost.is_none() {
            return;
        }
        self.ctx.set_paint(color(accent));
        self.ctx.set_stroke(Stroke::new(line));
        self.ctx.stroke_rect(&outline);
        match ghost {
            Some(ghost) => {
                // The drag is shown as a dashed outline over the sheet; the
                // picture itself moves when the button is let go.
                let r = to_px(ghost);
                self.ctx.set_stroke(
                    Stroke::new(line * 2.0).with_dashes(0.0, [6.0 * fixed, 4.0 * fixed]),
                );
                self.ctx.stroke_rect(&r);
            }
            None => {
                let size = HANDLE_SIZE * fixed;
                for grip in Grip::HANDLES {
                    // Edge handles are left off a frame too small for them.
                    if matches!(grip, Grip::North | Grip::East | Grip::South | Grip::West)
                        && frame.w * zoom < 4.0 * HANDLE_REACH
                        && frame.h * zoom < 4.0 * HANDLE_REACH
                    {
                        continue;
                    }
                    let (hx, hy) = grip.point(frame);
                    let cx = (pane.header_w + hx - pane.scroll_x) * s;
                    let cy = (HEADER_HEIGHT + hy - pane.scroll_y) * s;
                    let square = Rect::new(
                        cx - size / 2.0,
                        cy - size / 2.0,
                        cx + size / 2.0,
                        cy + size / 2.0,
                    );
                    self.ctx.set_paint(color([0xff, 0xff, 0xff, 0xff]));
                    self.ctx.fill_rect(&square);
                    self.ctx.set_paint(color(accent));
                    self.ctx.set_stroke(Stroke::new(line));
                    self.ctx.stroke_rect(&square);
                }
            }
        }
    }

    /// The cell a picture's top left corner is fastened in, for the status
    /// bar and for placing a pasted copy.
    pub fn object_cell(&self, index: usize) -> Option<CellRef> {
        let sheet = self.sheet()?;
        Some(match sheet.pictures.get(index)?.placement {
            Placement::TwoCell { from, .. } | Placement::OneCell { from, .. } => from.cell,
            Placement::Absolute { x, y, .. } => object::anchor_at(sheet, x, y).cell,
        })
    }
}

#[cfg(test)]
mod tests {
    use aster_sheets::{Anchor, CellStyle, Picture, Sheet, SheetKind, Workbook};

    use super::*;

    fn view() -> SheetView {
        let mut sheet = Sheet::empty("S", SheetKind::Worksheet);
        sheet.pictures.push(Picture::new(
            Placement::OneCell {
                from: Anchor {
                    cell: CellRef::new(2, 2),
                    dx: 0.0,
                    dy: 0.0,
                },
                width: 120.0,
                height: 80.0,
            },
            None,
            "a".into(),
            None,
        ));
        let book = Workbook {
            sheets: vec![sheet],
            styles: vec![CellStyle::default()],
            date1904: false,
            active_sheet: 0,
            names: Vec::new(),
        };
        let mut view = SheetView::new(Arc::new(book));
        view.resize(800, 600, 1.0);
        view
    }

    fn center_of(view: &SheetView, index: usize) -> (f64, f64) {
        let f = view.object_frame(index).unwrap();
        let s = f64::from(view.size().2);
        (
            (view.header_width() + f.x + f.w / 2.0) * s,
            (HEADER_HEIGHT + f.y + f.h / 2.0) * s,
        )
    }

    #[test]
    fn a_point_over_an_object_finds_it_and_a_point_over_cells_does_not() {
        let view = view();
        let (x, y) = center_of(&view, 0);
        assert_eq!(view.object_hit(x, y), Some((0, Grip::Body)));
        assert_eq!(view.object_hit(10.0, 40.0), None);
        // Over the headers nothing is hit.
        assert_eq!(view.object_hit(x, 5.0), None);
    }

    #[test]
    fn the_handles_of_the_selected_object_win_over_its_body() {
        let mut view = view();
        let f = view.object_frame(0).unwrap();
        let (x, y) = (view.header_width() + f.right(), HEADER_HEIGHT + f.bottom());
        // Unselected, the corner is only the body's edge.
        assert_eq!(view.object_hit(x - 2.0, y - 2.0), Some((0, Grip::Body)));
        view.select_object(Some(0));
        assert_eq!(view.object_hit(x, y), Some((0, Grip::SouthEast)));
    }

    #[test]
    fn scrolling_moves_what_a_point_means() {
        let mut view = view();
        let (x, y) = center_of(&view, 0);
        view.scroll_by(0.0, 60.0);
        assert_eq!(view.object_hit(x, y), None, "the object moved up");
        assert_eq!(view.object_hit(x, y - 60.0), Some((0, Grip::Body)));
    }

    #[test]
    fn selecting_and_ghosting_ask_for_a_redraw_and_a_stale_index_is_none() {
        let mut view = view();
        view.render();
        assert!(!view.needs_render());
        view.select_object(Some(0));
        assert!(view.needs_render());
        view.render();
        view.set_object_ghost(Some(SheetRect::new(10.0, 10.0, 50.0, 50.0)));
        assert!(view.needs_render());
        view.select_object(Some(7));
        assert_eq!(view.selected_object(), None);
    }

    #[test]
    fn the_frame_and_handles_are_drawn_in_the_accent_colour() {
        let mut view = view();
        view.select_object(Some(0));
        let f = view.object_frame(0).unwrap();
        let s = 1.0;
        let (x0, y0) = (
            ((view.header_width() + f.x) * s) as usize,
            ((HEADER_HEIGHT + f.y) * s) as usize,
        );
        let accent = view.style.accent;
        let pixmap = view.render();
        let width = usize::from(pixmap.width());
        let data = pixmap.data_as_u8_slice();
        // The centre of the top-left handle's border is accent.
        let at = |x: usize, y: usize| {
            let i = (y * width + x) * 4;
            [data[i], data[i + 1], data[i + 2]]
        };
        let found = (y0.saturating_sub(5)..y0 + 5)
            .flat_map(|y| (x0.saturating_sub(5)..x0 + 5).map(move |x| (x, y)))
            .any(|(x, y)| {
                let p = at(x, y);
                (0..3).all(|i| p[i].abs_diff(accent[i]) < 40)
            });
        assert!(found);
    }

    #[test]
    fn objects_are_found_and_framed_where_the_zoom_draws_them() {
        for percent in [25, 50, 200, 400] {
            let mut view = view();
            assert!(view.set_zoom(percent));
            let s = view.s();
            let f = view.object_frame(0).unwrap();
            // The frame is in sheet space; the window shows it times s.
            let (x, y) = (
                (view.header_width() + f.x + f.w / 2.0) * s,
                (HEADER_HEIGHT + f.y + f.h / 2.0) * s,
            );
            assert_eq!(
                view.object_hit(x, y),
                Some((0, Grip::Body)),
                "{percent} percent"
            );
        }
    }

    #[test]
    fn handles_keep_their_size_on_the_screen_at_any_zoom() {
        for percent in [25, 100, 400] {
            let mut view = view();
            view.set_zoom(percent);
            view.select_object(Some(0));
            let s = view.s();
            let f = view.object_frame(0).unwrap();
            let (x, y) = (
                (view.header_width() + f.right()) * s,
                (HEADER_HEIGHT + f.bottom()) * s,
            );
            // Five screen pixels off the corner is on the handle; ten is not.
            assert_eq!(
                view.object_hit(x + 5.0, y + 5.0).map(|h| h.1),
                Some(Grip::SouthEast),
                "{percent} percent"
            );
            assert_ne!(
                view.object_hit(x + 12.0, y + 12.0).map(|h| h.1),
                Some(Grip::SouthEast),
                "{percent} percent"
            );
        }
    }

    #[test]
    fn the_frame_follows_the_zoom_when_drawn() {
        let mut view = view();
        view.set_zoom(200);
        view.select_object(Some(0));
        let f = view.object_frame(0).unwrap();
        let s = view.s();
        let (x0, y0) = (
            ((view.header_width() + f.x) * s) as usize,
            ((HEADER_HEIGHT + f.y) * s) as usize,
        );
        let accent = view.style.accent;
        let pixmap = view.render();
        let width = usize::from(pixmap.width());
        let data = pixmap.data_as_u8_slice();
        let found = (y0.saturating_sub(2)..y0 + 2).any(|y| {
            (x0 + 20..x0 + 100).any(|x| {
                let i = (y * width + x) * 4;
                (0..3).all(|c| data[i + c].abs_diff(accent[c]) < 110)
            })
        });
        assert!(found, "the top edge is drawn at the zoomed place");
    }
}
