//! Pictures and charts as objects on a sheet: where they are in sheet
//! space, which one is under a point, and how a drag or the arrow keys
//! change their place.
//!
//! Sheet space is logical pixels from the top left of cell A1 (no headers),
//! the same unit the columns and rows are measured in. A [`Placement`] is
//! tied to cells (or, for an absolute one, to the sheet); [`placement_rect`]
//! turns it into a [`Rect`] and [`placed`] turns a rectangle back into a
//! placement *of the same kind*, the way Excel rewrites an anchor after a
//! move or resize: a two-cell anchor gets new `from` and `to` cells with
//! offsets, a one-cell anchor a new `from` and its size, an absolute anchor
//! a new position and size. Hidden columns and rows have no width or height,
//! so a point inside one belongs to the next visible line.
//!
//! Everything here is a plain function of the sheet and the numbers, so the
//! window, the assistant's tools and the tests all use the same geometry.

use crate::address::{CellRef, MAX_COLUMNS, MAX_ROWS};
use crate::model::{Anchor, Picture, Placement, Sheet};

/// The smallest width or height an object keeps, logical pixels.
pub const MIN_OBJECT_SIZE: f64 = 8.0;
/// The largest, so that a drag cannot make an object the sheet cannot hold.
pub const MAX_OBJECT_SIZE: f64 = 100_000.0;

/// A rectangle in sheet space.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(&self) -> f64 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }

    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x <= self.right() && y >= self.y && y <= self.bottom()
    }
}

/// The eight handles on an object's frame, and the object itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    /// Inside the frame: dragging moves the object.
    Body,
    NorthWest,
    North,
    NorthEast,
    East,
    SouthEast,
    South,
    SouthWest,
    West,
}

impl Grip {
    /// The handles in drawing order.
    pub const HANDLES: [Grip; 8] = [
        Grip::NorthWest,
        Grip::North,
        Grip::NorthEast,
        Grip::East,
        Grip::SouthEast,
        Grip::South,
        Grip::SouthWest,
        Grip::West,
    ];

    /// Where the handle sits on a frame.
    pub fn point(self, r: Rect) -> (f64, f64) {
        let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        match self {
            Grip::Body => (cx, cy),
            Grip::NorthWest => (r.x, r.y),
            Grip::North => (cx, r.y),
            Grip::NorthEast => (r.right(), r.y),
            Grip::East => (r.right(), cy),
            Grip::SouthEast => (r.right(), r.bottom()),
            Grip::South => (cx, r.bottom()),
            Grip::SouthWest => (r.x, r.bottom()),
            Grip::West => (r.x, cy),
        }
    }

    fn sides(self) -> (i8, i8) {
        // Which edge moves on each axis: -1 the left/top, 1 the right/bottom.
        match self {
            Grip::Body => (0, 0),
            Grip::NorthWest => (-1, -1),
            Grip::North => (0, -1),
            Grip::NorthEast => (1, -1),
            Grip::East => (1, 0),
            Grip::SouthEast => (1, 1),
            Grip::South => (0, 1),
            Grip::SouthWest => (-1, 1),
            Grip::West => (-1, 0),
        }
    }
}

/// The rectangle a placement covers on `sheet`.
pub fn placement_rect(sheet: &Sheet, placement: &Placement) -> Rect {
    let at = |a: &Anchor| {
        (
            sheet.columns.offset(a.cell.col) + a.dx,
            sheet.row_sizes.offset(a.cell.row) + a.dy,
        )
    };
    match placement {
        Placement::TwoCell { from, to } => {
            let (x0, y0) = at(from);
            let (x1, y1) = at(to);
            Rect::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
        }
        Placement::OneCell {
            from,
            width,
            height,
        } => {
            let (x0, y0) = at(from);
            Rect::new(x0, y0, *width, *height)
        }
        Placement::Absolute {
            x,
            y,
            width,
            height,
        } => Rect::new(*x, *y, *width, *height),
    }
}

/// The anchor of a point of sheet space: the cell it is in and how far into
/// it. A point past the last row or column is held at its edge.
pub fn anchor_at(sheet: &Sheet, x: f64, y: f64) -> Anchor {
    let x = x.max(0.0);
    let y = y.max(0.0);
    let col = sheet.columns.index_at(x).min(MAX_COLUMNS - 1);
    let row = sheet.row_sizes.index_at(y).min(MAX_ROWS - 1);
    Anchor {
        cell: CellRef::new(row, col),
        dx: (x - sheet.columns.offset(col)).max(0.0),
        dy: (y - sheet.row_sizes.offset(row)).max(0.0),
    }
}

/// A placement of the same kind as `like` covering `rect`.
pub fn placed(sheet: &Sheet, like: &Placement, rect: Rect) -> Placement {
    let rect = Rect {
        x: rect.x.max(0.0),
        y: rect.y.max(0.0),
        w: rect.w.clamp(MIN_OBJECT_SIZE, MAX_OBJECT_SIZE),
        h: rect.h.clamp(MIN_OBJECT_SIZE, MAX_OBJECT_SIZE),
    };
    match like {
        Placement::TwoCell { .. } => Placement::TwoCell {
            from: anchor_at(sheet, rect.x, rect.y),
            to: anchor_at(sheet, rect.right(), rect.bottom()),
        },
        Placement::OneCell { .. } => Placement::OneCell {
            from: anchor_at(sheet, rect.x, rect.y),
            width: rect.w,
            height: rect.h,
        },
        Placement::Absolute { .. } => Placement::Absolute {
            x: rect.x,
            y: rect.y,
            width: rect.w,
            height: rect.h,
        },
    }
}

/// The picture under a point of sheet space: the one drawn last, which is
/// on top. A thin object is still hit within `slop` pixels of its frame.
pub fn object_at(sheet: &Sheet, x: f64, y: f64, slop: f64) -> Option<usize> {
    sheet.pictures.iter().enumerate().rev().find_map(|(i, p)| {
        let r = placement_rect(sheet, &p.placement);
        let grown = Rect::new(r.x - slop, r.y - slop, r.w + 2.0 * slop, r.h + 2.0 * slop);
        (r.w >= 1.0 && r.h >= 1.0 && grown.contains(x, y)).then_some(i)
    })
}

/// Which handle (or the body) of a frame is under a point, `reach` pixels
/// being how close counts for a handle. Handles win over the body, and
/// corners over edges.
pub fn grip_at(frame: Rect, x: f64, y: f64, reach: f64) -> Option<Grip> {
    // A small frame leaves room for its handles outside it, so the corner
    // handles come first; edge handles are not offered where they would
    // overlap the corners.
    let near = |g: Grip| {
        let (px, py) = g.point(frame);
        (x - px).abs() <= reach && (y - py).abs() <= reach
    };
    let corners = [
        Grip::NorthWest,
        Grip::NorthEast,
        Grip::SouthEast,
        Grip::SouthWest,
    ];
    if let Some(g) = corners.into_iter().find(|g| near(*g)) {
        return Some(g);
    }
    let room = frame.w >= 4.0 * reach && frame.h >= 4.0 * reach;
    let edges = [Grip::North, Grip::East, Grip::South, Grip::West];
    if let Some(g) = edges.into_iter().find(|g| {
        near(*g) && (room || matches!(g, Grip::North | Grip::South) == (frame.w >= frame.h))
    }) {
        return Some(g);
    }
    frame.contains(x, y).then_some(Grip::Body)
}

/// The frame after dragging `grip` by (`dx`, `dy`) from `start`. With
/// `keep_ratio` a corner (or edge) keeps the frame's shape, as Shift does.
/// The frame never gets under [`MIN_OBJECT_SIZE`] and never goes left of or
/// above the sheet's corner.
pub fn dragged(start: Rect, grip: Grip, dx: f64, dy: f64, keep_ratio: bool) -> Rect {
    if grip == Grip::Body {
        return Rect::new(
            (start.x + dx).max(0.0),
            (start.y + dy).max(0.0),
            start.w,
            start.h,
        );
    }
    let (sx, sy) = grip.sides();
    let (mut left, mut top, mut right, mut bottom) =
        (start.x, start.y, start.right(), start.bottom());
    match sx {
        -1 => left += dx,
        1 => right += dx,
        _ => {}
    }
    match sy {
        -1 => top += dy,
        1 => bottom += dy,
        _ => {}
    }
    if keep_ratio && start.w > 0.0 && start.h > 0.0 {
        let ratio = start.w / start.h;
        let (w, h) = (right - left, bottom - top);
        // The axis that moved more decides; an edge handle moves one axis.
        let (new_w, new_h) = if sx == 0 {
            (h * ratio, h)
        } else if sy == 0 || (w / start.w - 1.0).abs() >= (h / start.h - 1.0).abs() {
            (w, w / ratio)
        } else {
            (h * ratio, h)
        };
        let (new_w, new_h) = (new_w.max(MIN_OBJECT_SIZE), new_h.max(MIN_OBJECT_SIZE));
        // The edge opposite the handle stays; a middle handle keeps the
        // centre of the other axis.
        match sx {
            -1 => left = right - new_w,
            1 => right = left + new_w,
            _ => {
                let centre = (start.x + start.right()) / 2.0;
                left = centre - new_w / 2.0;
                right = left + new_w;
            }
        }
        match sy {
            -1 => top = bottom - new_h,
            1 => bottom = top + new_h,
            _ => {
                let centre = (start.y + start.bottom()) / 2.0;
                top = centre - new_h / 2.0;
                bottom = top + new_h;
            }
        }
    }
    // Dragging an edge past the opposite one stops at the smallest size.
    if right - left < MIN_OBJECT_SIZE {
        if sx == -1 {
            left = right - MIN_OBJECT_SIZE;
        } else {
            right = left + MIN_OBJECT_SIZE;
        }
    }
    if bottom - top < MIN_OBJECT_SIZE {
        if sy == -1 {
            top = bottom - MIN_OBJECT_SIZE;
        } else {
            bottom = top + MIN_OBJECT_SIZE;
        }
    }
    if left < 0.0 {
        left = 0.0;
        if right - left < MIN_OBJECT_SIZE {
            right = MIN_OBJECT_SIZE;
        }
    }
    if top < 0.0 {
        top = 0.0;
        if bottom - top < MIN_OBJECT_SIZE {
            bottom = MIN_OBJECT_SIZE;
        }
    }
    Rect::new(left, top, right - left, bottom - top)
}

/// The size a picture of `natural` pixels is put at: its own size, brought
/// down to fit `room` (the visible area) with its shape kept.
pub fn fitted(natural: (f64, f64), room: (f64, f64)) -> (f64, f64) {
    let (w, h) = (natural.0.max(1.0), natural.1.max(1.0));
    let room = (room.0.max(MIN_OBJECT_SIZE), room.1.max(MIN_OBJECT_SIZE));
    let scale = (room.0 / w).min(room.1 / h).min(1.0);
    (
        (w * scale).round().max(MIN_OBJECT_SIZE),
        (h * scale).round().max(MIN_OBJECT_SIZE),
    )
}

/// `base` followed by the lowest number no picture of the sheet already
/// uses: `Picture 1`, `Picture 2`.
pub fn free_name(sheet: &Sheet, base: &str) -> String {
    (1u32..)
        .map(|n| format!("{base} {n}"))
        .find(|name| !sheet.pictures.iter().any(|p| &p.name == name))
        .unwrap_or_else(|| base.to_owned())
}

/// A picture with its placement moved the way inserting or deleting rows or
/// columns moves it: the anchors' cells follow; one on a deleted line goes
/// to the first line after those.
pub fn moved_by_lines(picture: &mut Picture, lines: &crate::structure::Lines) {
    let place = |anchor: &mut Anchor| {
        let line = if lines.columns {
            &mut anchor.cell.col
        } else {
            &mut anchor.cell.row
        };
        *line = lines.moved(*line).unwrap_or(lines.at);
    };
    match &mut picture.placement {
        Placement::TwoCell { from, to } => {
            place(from);
            place(to);
        }
        Placement::OneCell { from, .. } => place(from),
        Placement::Absolute { .. } => {}
    }
}

/// What the file holds of a sheet's pictures once `saved` was written over
/// a file that held `base`: the pictures that were kept keep the order of
/// their anchors, those put on the sheet since follow in the sheet's order,
/// and every one has the place in the drawing it now has (its `origin`).
/// Pictures `base` had and `saved` has not are gone.
pub fn after_save(base: &[Picture], saved: &[Picture]) -> Vec<Picture> {
    let origin_of = |id: u64| base.iter().find(|b| b.id == id).map(|b| b.origin);
    let mut kept: Vec<(usize, &Picture)> = saved
        .iter()
        .filter_map(|p| origin_of(p.id).map(|o| (o.unwrap_or(usize::MAX), p)))
        .collect();
    kept.sort_by_key(|(o, _)| *o);
    let added = saved.iter().filter(|p| origin_of(p.id).is_none());
    kept.into_iter()
        .map(|(_, p)| p)
        .chain(added)
        .enumerate()
        .map(|(origin, p)| Picture {
            origin: Some(origin),
            ..p.clone()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{SheetBuilder, SheetKind};

    fn sheet() -> Sheet {
        SheetBuilder::new("S", SheetKind::Worksheet).finish()
    }

    fn two(c0: u32, r0: u32, c1: u32, r1: u32) -> Placement {
        Placement::TwoCell {
            from: Anchor {
                cell: CellRef::new(r0, c0),
                dx: 0.0,
                dy: 0.0,
            },
            to: Anchor {
                cell: CellRef::new(r1, c1),
                dx: 0.0,
                dy: 0.0,
            },
        }
    }

    #[test]
    fn a_two_cell_anchor_covers_its_cells_and_comes_back_the_same() {
        let s = sheet();
        let p = two(1, 2, 4, 6);
        let r = placement_rect(&s, &p);
        assert_eq!(r, Rect::new(64.0, 40.0, 192.0, 80.0));
        assert_eq!(placed(&s, &p, r), p);
    }

    #[test]
    fn offsets_inside_cells_survive_a_round_trip() {
        let s = sheet();
        let p = Placement::TwoCell {
            from: Anchor {
                cell: CellRef::new(1, 1),
                dx: 10.5,
                dy: 3.0,
            },
            to: Anchor {
                cell: CellRef::new(5, 3),
                dx: 20.0,
                dy: 7.0,
            },
        };
        assert_eq!(placed(&s, &p, placement_rect(&s, &p)), p);
    }

    #[test]
    fn one_cell_and_absolute_keep_their_kind() {
        let s = sheet();
        let one = Placement::OneCell {
            from: Anchor {
                cell: CellRef::new(3, 2),
                dx: 4.0,
                dy: 0.0,
            },
            width: 100.0,
            height: 50.0,
        };
        let r = placement_rect(&s, &one);
        assert_eq!(r, Rect::new(132.0, 60.0, 100.0, 50.0));
        let moved = placed(&s, &one, Rect::new(200.0, 100.0, 120.0, 60.0));
        assert_eq!(
            moved,
            Placement::OneCell {
                from: Anchor {
                    cell: CellRef::new(5, 3),
                    dx: 8.0,
                    dy: 0.0,
                },
                width: 120.0,
                height: 60.0,
            }
        );
        let abs = Placement::Absolute {
            x: 10.0,
            y: 20.0,
            width: 30.0,
            height: 40.0,
        };
        assert_eq!(
            placed(&s, &abs, Rect::new(11.0, 22.0, 33.0, 44.0)),
            Placement::Absolute {
                x: 11.0,
                y: 22.0,
                width: 33.0,
                height: 44.0
            }
        );
    }

    #[test]
    fn hidden_and_resized_lines_are_followed() {
        let mut s = sheet();
        // Column C (2) is hidden, column B (1) is 100 wide, row 2 is tall.
        s.columns.set(2, 3, 0.0);
        s.columns.set(1, 2, 100.0);
        s.row_sizes.set(2, 3, 50.0);
        let p = two(1, 1, 4, 4);
        let r = placement_rect(&s, &p);
        // From B2 to E5: B (100) + C (0) + D (64) wide, rows 2..4.
        assert_eq!(r.x, 64.0);
        assert_eq!(r.w, 164.0);
        assert_eq!(r.h, 20.0 + 50.0 + 20.0);
        // A point inside the hidden column belongs to the next visible one.
        let back = anchor_at(&s, 64.0 + 100.0, 25.0);
        assert_eq!(back.cell, CellRef::new(1, 3));
        assert_eq!(back.dx, 0.0);
        // Round trip through a rectangle moved right by 30.
        let moved = placed(&s, &p, Rect::new(r.x + 30.0, r.y, r.w, r.h));
        let again = placement_rect(&s, &moved);
        assert!((again.x - (r.x + 30.0)).abs() < 1e-9);
        assert!((again.w - r.w).abs() < 1e-9);
    }

    #[test]
    fn the_last_drawn_object_is_the_one_hit() {
        let mut s = sheet();
        s.pictures
            .push(Picture::new(two(0, 0, 4, 4), None, "a".into(), None));
        s.pictures
            .push(Picture::new(two(2, 2, 6, 6), None, "b".into(), None));
        assert_eq!(object_at(&s, 3.0, 3.0, 0.0), Some(0));
        assert_eq!(object_at(&s, 150.0, 60.0, 0.0), Some(1));
        assert_eq!(object_at(&s, 900.0, 900.0, 0.0), None);
        // Near the frame counts with a slop.
        assert_eq!(object_at(&s, 256.0 + 4.0, 3.0, 5.0), Some(0));
        assert_eq!(object_at(&s, 256.0 + 8.0, 3.0, 5.0), None);
    }

    #[test]
    fn handles_win_over_the_body_and_corners_over_edges() {
        let f = Rect::new(100.0, 100.0, 200.0, 100.0);
        assert_eq!(grip_at(f, 100.0, 100.0, 5.0), Some(Grip::NorthWest));
        assert_eq!(grip_at(f, 300.0, 200.0, 5.0), Some(Grip::SouthEast));
        assert_eq!(grip_at(f, 200.0, 100.0, 5.0), Some(Grip::North));
        assert_eq!(grip_at(f, 300.0, 150.0, 5.0), Some(Grip::East));
        assert_eq!(grip_at(f, 200.0, 150.0, 5.0), Some(Grip::Body));
        assert_eq!(grip_at(f, 50.0, 50.0, 5.0), None);
    }

    #[test]
    fn moving_and_resizing_follow_the_pointer() {
        let f = Rect::new(100.0, 100.0, 200.0, 100.0);
        assert_eq!(
            dragged(f, Grip::Body, 10.0, -20.0, false),
            Rect::new(110.0, 80.0, 200.0, 100.0)
        );
        // Not off the sheet.
        assert_eq!(dragged(f, Grip::Body, -500.0, -500.0, false).x, 0.0);
        assert_eq!(
            dragged(f, Grip::SouthEast, 20.0, 30.0, false),
            Rect::new(100.0, 100.0, 220.0, 130.0)
        );
        assert_eq!(
            dragged(f, Grip::NorthWest, 20.0, 10.0, false),
            Rect::new(120.0, 110.0, 180.0, 90.0)
        );
        // Dragged past the opposite edge stops at the minimum size.
        let tiny = dragged(f, Grip::East, -500.0, 0.0, false);
        assert_eq!(tiny.w, MIN_OBJECT_SIZE);
        assert_eq!(tiny.x, 100.0);
    }

    #[test]
    fn shift_keeps_the_shape() {
        let f = Rect::new(100.0, 100.0, 200.0, 100.0);
        let r = dragged(f, Grip::SouthEast, 100.0, 5.0, true);
        assert_eq!(r.w, 300.0);
        assert_eq!(r.h, 150.0);
        assert_eq!((r.x, r.y), (100.0, 100.0));
        // From the top left the opposite corner stays.
        let r = dragged(f, Grip::NorthWest, -20.0, 0.0, true);
        assert_eq!(r.right(), 300.0);
        assert_eq!(r.bottom(), 200.0);
        assert!((r.w / r.h - 2.0).abs() < 1e-9);
        // An edge handle scales the other axis around the centre.
        let r = dragged(f, Grip::East, 100.0, 0.0, true);
        assert_eq!(r.w, 300.0);
        assert_eq!(r.h, 150.0);
        assert_eq!(r.y, 75.0);
    }

    #[test]
    fn a_picture_is_fitted_to_the_room_with_its_shape() {
        assert_eq!(fitted((100.0, 50.0), (800.0, 600.0)), (100.0, 50.0));
        assert_eq!(fitted((2000.0, 1000.0), (800.0, 600.0)), (800.0, 400.0));
        assert_eq!(fitted((1000.0, 3000.0), (800.0, 600.0)), (200.0, 600.0));
    }

    #[test]
    fn names_count_up() {
        let mut s = sheet();
        assert_eq!(free_name(&s, "Chart"), "Chart 1");
        s.pictures
            .push(Picture::new(two(0, 0, 1, 1), None, "Chart 1".into(), None));
        s.pictures
            .push(Picture::new(two(0, 0, 1, 1), None, "Chart 3".into(), None));
        assert_eq!(free_name(&s, "Chart"), "Chart 2");
    }

    #[test]
    fn lines_move_a_placement_like_the_file_does() {
        let mut p = Picture::new(two(2, 4, 5, 8), None, "p".into(), None);
        let lines = crate::structure::Lines {
            columns: false,
            at: 3,
            count: 2,
            insert: true,
        };
        moved_by_lines(&mut p, &lines);
        assert_eq!(p.placement, two(2, 6, 5, 10));
        let lines = crate::structure::Lines {
            columns: true,
            at: 0,
            count: 1,
            insert: false,
        };
        moved_by_lines(&mut p, &lines);
        assert_eq!(p.placement, two(1, 6, 4, 10));
    }

    #[test]
    fn after_a_save_the_pictures_are_numbered_as_the_file_has_them() {
        let pic = |id: u64, origin: Option<usize>| Picture {
            id,
            origin,
            ..Picture::new(
                Placement::Absolute {
                    x: 0.0,
                    y: 0.0,
                    width: 10.0,
                    height: 10.0,
                },
                None,
                String::new(),
                None,
            )
        };
        let base = [pic(1, Some(0)), pic(2, Some(1)), pic(3, Some(2))];
        // Two is deleted, a new one (9) is first in the sheet's order.
        let saved = [pic(9, None), pic(3, Some(2)), pic(1, Some(0))];
        let after = after_save(&base, &saved);
        let ids: Vec<(u64, Option<usize>)> = after.iter().map(|p| (p.id, p.origin)).collect();
        assert_eq!(ids, [(1, Some(0)), (3, Some(1)), (9, Some(2))]);
    }
}
