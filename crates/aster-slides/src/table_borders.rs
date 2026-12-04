//! Borders of table cells: which line is drawn on each edge, setting lines
//! on a range of cells, and what a selection's edges look like.
//!
//! A cell has four sides (`borders`, left, top, right, bottom), each either
//! its own (`own_borders`: the file or the user gave it, a line or "no
//! line") or the table style's. Two cells that touch both have a say about
//! the edge between them; PowerPoint keeps both the same, and so does
//! [`Table::set_borders`]. Where they differ (a file written by something
//! else) the edge shows what [`EdgeGrid`] works out, and the view draws
//! exactly that:
//!
//! - a side the cell sets itself beats one it takes from the style, so a
//!   cell's "no line" hides the style's line on its edge, and so does the
//!   neighbour's;
//! - where both set one, the cell below or to the right wins (the later one
//!   is painted over the earlier one);
//! - a merged cell has the edges of the whole area; a covered cell's own
//!   side counts on the area's edge as well as the top left cell's, since
//!   PowerPoint writes the right and bottom lines of a merged area on the
//!   cells that are covered.
//!
//! Diagonals are the cell's own (`diagonals`) and a style gives none.

use crate::{CellRange, Outline, Table};

/// A set of edges: the four outer ones of a range, the lines between its
/// cells, and the cells' diagonals.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Edges(u8);

impl Edges {
    pub const NONE: Edges = Edges(0);
    pub const TOP: Edges = Edges(1);
    pub const BOTTOM: Edges = Edges(2);
    pub const LEFT: Edges = Edges(4);
    pub const RIGHT: Edges = Edges(8);
    /// The lines between rows.
    pub const INSIDE_H: Edges = Edges(16);
    /// The lines between columns.
    pub const INSIDE_V: Edges = Edges(32);
    /// Top left to bottom right in each cell.
    pub const DIAGONAL_DOWN: Edges = Edges(64);
    /// Bottom left to top right in each cell.
    pub const DIAGONAL_UP: Edges = Edges(128);
    /// The four outer edges of the range.
    pub const OUTSIDE: Edges = Edges(15);
    /// Every line between cells of the range.
    pub const INSIDE: Edges = Edges(48);
    /// "All borders": outside and inside, no diagonals.
    pub const ALL: Edges = Edges(63);
    /// Everything, diagonals too: what "no border" clears.
    pub const EVERY: Edges = Edges(255);

    pub fn contains(self, other: Edges) -> bool {
        self.0 & other.0 == other.0 && other.0 != 0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn of(kind: EdgeKind) -> Edges {
        match kind {
            EdgeKind::Top => Edges::TOP,
            EdgeKind::Bottom => Edges::BOTTOM,
            EdgeKind::Left => Edges::LEFT,
            EdgeKind::Right => Edges::RIGHT,
            EdgeKind::InsideH => Edges::INSIDE_H,
            EdgeKind::InsideV => Edges::INSIDE_V,
            EdgeKind::DiagonalDown => Edges::DIAGONAL_DOWN,
            EdgeKind::DiagonalUp => Edges::DIAGONAL_UP,
        }
    }
}

impl std::ops::BitOr for Edges {
    type Output = Edges;
    fn bitor(self, other: Edges) -> Edges {
        Edges(self.0 | other.0)
    }
}

/// One kind of edge a menu asks about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeKind {
    Top,
    Bottom,
    Left,
    Right,
    InsideH,
    InsideV,
    DiagonalDown,
    DiagonalUp,
}

impl EdgeKind {
    pub const ALL: [EdgeKind; 8] = [
        EdgeKind::Top,
        EdgeKind::Bottom,
        EdgeKind::Left,
        EdgeKind::Right,
        EdgeKind::InsideH,
        EdgeKind::InsideV,
        EdgeKind::DiagonalDown,
        EdgeKind::DiagonalUp,
    ];
}

/// What the edges of one kind in a selection show.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EdgeState {
    /// None of them has a line.
    NoLine,
    /// All have this line.
    Line(Outline),
    /// They differ.
    Mixed,
}

fn set_side(
    table: &mut Table,
    at: (usize, usize),
    side: usize,
    line: Option<Outline>,
    did: &mut bool,
) {
    let Some(cell) = table.cell_mut(at) else {
        return;
    };
    // A line the cell has already keeps its cap and its join: the saver
    // changes the element it has and leaves those as they are.
    let line = match (line, cell.borders[side]) {
        (Some(new), Some(old)) if cell.own_borders[side] => Some(Outline {
            cap: old.cap,
            join: old.join,
            ..new
        }),
        (line, _) => line,
    };
    if !cell.own_borders[side] || cell.borders[side] != line {
        cell.own_borders[side] = true;
        cell.borders[side] = line;
        *did = true;
    }
}

/// A straight run of one line along the table's grid, for drawing: the
/// grid line number, and the columns (a horizontal run) or rows (a vertical
/// one) it covers, `from` to `to` (excluded).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    pub horizontal: bool,
    /// Which line of the grid: `0..=rows` for a horizontal run (above row
    /// `line`), `0..=columns` for a vertical one (left of column `line`).
    pub line: usize,
    pub from: usize,
    pub to: usize,
    pub outline: Outline,
}

const LEFT: usize = 0;
const TOP: usize = 1;
const RIGHT: usize = 2;
const BOTTOM: usize = 3;

/// The table's grid with the cell that shows each place worked out once,
/// so that the edges can be asked for cheaply.
pub struct EdgeGrid<'t> {
    table: &'t Table,
    rows: usize,
    cols: usize,
    /// The cell that shows each place, row by row.
    origin: Vec<(usize, usize)>,
}

/// What one side of a cell says: whether the cell sets it itself, and the
/// line.
type Side = (bool, Option<Outline>);

impl<'t> EdgeGrid<'t> {
    fn shown_by(&self, (r, c): (usize, usize)) -> (usize, usize) {
        self.origin[r * self.cols + c]
    }

    /// What the cell at `at` says about its `side`, taking the area's top
    /// left cell's word where the cell is covered and has none of its own.
    fn side(&self, at: (usize, usize), side: usize) -> Side {
        let Some(cell) = self.table.cell(at) else {
            return (false, None);
        };
        if cell.own_borders[side] {
            return (true, cell.borders[side]);
        }
        let origin = self.shown_by(at);
        if origin != at
            && let Some(top_left) = self.table.cell(origin)
            && top_left.own_borders[side]
        {
            return (true, top_left.borders[side]);
        }
        (false, cell.borders[side])
    }

    /// The line the two sides that meet show.
    fn pick(first: Option<Side>, second: Option<Side>) -> Option<Outline> {
        match (first, second) {
            (Some(a), Some(b)) => match (a.0, b.0) {
                (_, true) => b.1,
                (true, false) => a.1,
                (false, false) => b.1.or(a.1),
            },
            (Some(only), None) | (None, Some(only)) => only.1,
            (None, None) => None,
        }
    }

    /// The line on the horizontal grid line `line` (above row `line`) under
    /// column `column`. `None` where no edge is: the two places belong to
    /// one merged cell. `Some(None)` is an edge with no line.
    pub fn horizontal(&self, line: usize, column: usize) -> Option<Option<Outline>> {
        if column >= self.cols || line > self.rows {
            return None;
        }
        let above = (line > 0).then(|| (line - 1, column));
        let below = (line < self.rows).then_some((line, column));
        if let (Some(a), Some(b)) = (above, below)
            && self.shown_by(a) == self.shown_by(b)
        {
            return None;
        }
        Some(Self::pick(
            above.map(|at| self.side(at, BOTTOM)),
            below.map(|at| self.side(at, TOP)),
        ))
    }

    /// The line on the vertical grid line `line` (left of column `line`)
    /// beside row `row`.
    pub fn vertical(&self, row: usize, line: usize) -> Option<Option<Outline>> {
        if row >= self.rows || line > self.cols {
            return None;
        }
        let left = (line > 0).then(|| (row, line - 1));
        let right = (line < self.cols).then_some((row, line));
        if let (Some(a), Some(b)) = (left, right)
            && self.shown_by(a) == self.shown_by(b)
        {
            return None;
        }
        Some(Self::pick(
            left.map(|at| self.side(at, RIGHT)),
            right.map(|at| self.side(at, LEFT)),
        ))
    }

    /// Every line to draw, runs of the same line along the grid joined so
    /// that a dash pattern goes on across cells.
    pub fn segments(&self) -> Vec<Segment> {
        let mut out = Vec::new();
        for line in 0..=self.rows {
            let mut run: Option<Segment> = None;
            for column in 0..self.cols {
                let found = self.horizontal(line, column).flatten();
                run = join(&mut out, run, found, true, line, column);
            }
            out.extend(run);
        }
        for line in 0..=self.cols {
            let mut run: Option<Segment> = None;
            for row in 0..self.rows {
                let found = self.vertical(row, line).flatten();
                run = join(&mut out, run, found, false, line, row);
            }
            out.extend(run);
        }
        out
    }
}

/// Extend `run` by the cell at `at` when it has the same line, else push it
/// out and start a new one.
fn join(
    out: &mut Vec<Segment>,
    run: Option<Segment>,
    found: Option<Outline>,
    horizontal: bool,
    line: usize,
    at: usize,
) -> Option<Segment> {
    match (run, found) {
        (Some(mut run), Some(outline)) if run.outline == outline && run.to == at => {
            run.to = at + 1;
            Some(run)
        }
        (run, found) => {
            out.extend(run);
            found.map(|outline| Segment {
                horizontal,
                line,
                from: at,
                to: at + 1,
                outline,
            })
        }
    }
}

impl Table {
    /// The table's grid for asking about edges.
    pub fn edge_grid(&self) -> EdgeGrid<'_> {
        let (rows, cols) = (self.rows.len(), self.columns.len());
        let mut origin: Vec<(usize, usize)> = (0..rows * cols.max(1))
            .map(|i| (i / cols.max(1), i % cols.max(1)))
            .collect();
        if cols == 0 {
            origin.clear();
        }
        for (r, row) in self.rows.iter().enumerate() {
            for (c, cell) in row.cells.iter().enumerate().take(cols) {
                if cell.merged || (cell.span.0 <= 1 && cell.span.1 <= 1) {
                    continue;
                }
                let r1 = (r + cell.span.1.max(1) as usize).min(rows);
                let c1 = (c + cell.span.0.max(1) as usize).min(cols);
                for rr in r..r1 {
                    for cc in c..c1 {
                        origin[rr * cols + cc] = (r, c);
                    }
                }
            }
        }
        EdgeGrid {
            table: self,
            rows,
            cols,
            origin,
        }
    }

    /// What the edges of `kind` of the range show; `None` when the range
    /// has no such edge (the lines between rows of a range of one row).
    /// `range` should be [`Table::widen`]ed.
    pub fn edge_state(&self, range: CellRange, kind: EdgeKind) -> Option<EdgeState> {
        let (rows, cols) = (self.rows.len(), self.columns.len());
        if range.last.0 >= rows || range.last.1 >= cols {
            return None;
        }
        let grid = self.edge_grid();
        let mut lines: Vec<Option<Outline>> = Vec::new();
        match kind {
            EdgeKind::Top | EdgeKind::Bottom | EdgeKind::InsideH => {
                let wanted: Vec<usize> = match kind {
                    EdgeKind::Top => vec![range.first.0],
                    EdgeKind::Bottom => vec![range.last.0 + 1],
                    _ => (range.first.0 + 1..=range.last.0).collect(),
                };
                for line in wanted {
                    for column in range.first.1..=range.last.1 {
                        lines.extend(grid.horizontal(line, column));
                    }
                }
            }
            EdgeKind::Left | EdgeKind::Right | EdgeKind::InsideV => {
                let wanted: Vec<usize> = match kind {
                    EdgeKind::Left => vec![range.first.1],
                    EdgeKind::Right => vec![range.last.1 + 1],
                    _ => (range.first.1 + 1..=range.last.1).collect(),
                };
                for line in wanted {
                    for row in range.first.0..=range.last.0 {
                        lines.extend(grid.vertical(row, line));
                    }
                }
            }
            EdgeKind::DiagonalDown | EdgeKind::DiagonalUp => {
                let which = usize::from(kind == EdgeKind::DiagonalUp);
                for at in self.origins_in(range) {
                    lines.push(self.cell(at)?.diagonals[which]);
                }
            }
        }
        let first = *lines.first()?;
        if lines.iter().any(|line| *line != first) {
            return Some(EdgeState::Mixed);
        }
        Some(match first {
            Some(line) => EdgeState::Line(line),
            None => EdgeState::NoLine,
        })
    }

    /// Put `line` (`None` for "no line") on the `edges` of the cells of
    /// `range`, which is widened over merged cells first. A line between
    /// two cells is written on both, so they agree; a merged cell has the
    /// edges of its whole area, written on the cells along them. The sides
    /// become the cells' own, so that a "no line" hides the style's line.
    /// False when nothing changed.
    pub fn set_borders(&mut self, range: CellRange, edges: Edges, line: Option<Outline>) -> bool {
        let range = self.widen(range);
        let (rows, cols) = (self.rows.len(), self.columns.len());
        if edges.is_empty() || range.last.0 >= rows || range.last.1 >= cols {
            return false;
        }
        let changed = std::cell::Cell::new(false);
        let set = |table: &mut Table, at: (usize, usize), side: usize| {
            let mut did = false;
            set_side(table, at, side, line, &mut did);
            if did {
                changed.set(true);
            }
        };
        // The areas of the range: every cell is one (a merged cell is its
        // whole area).
        let mut areas: Vec<(usize, usize, usize, usize)> = Vec::new();
        for r in range.first.0..=range.last.0 {
            for c in range.first.1..=range.last.1 {
                let Some(cell) = self.cell((r, c)) else {
                    continue;
                };
                if cell.merged {
                    continue;
                }
                let r1 = (r + cell.span.1.max(1) as usize).min(rows);
                let c1 = (c + cell.span.0.max(1) as usize).min(cols);
                areas.push((r, r1, c, c1));
            }
        }
        for (r0, r1, c0, c1) in areas {
            let top = if r0 == range.first.0 {
                Edges::TOP
            } else {
                Edges::INSIDE_H
            };
            let bottom = if r1 - 1 == range.last.0 {
                Edges::BOTTOM
            } else {
                Edges::INSIDE_H
            };
            let left = if c0 == range.first.1 {
                Edges::LEFT
            } else {
                Edges::INSIDE_V
            };
            let right = if c1 - 1 == range.last.1 {
                Edges::RIGHT
            } else {
                Edges::INSIDE_V
            };
            if edges.contains(top) {
                for c in c0..c1 {
                    set(self, (r0, c), TOP);
                    if r0 > 0 {
                        set(self, (r0 - 1, c), BOTTOM);
                    }
                }
            }
            if edges.contains(bottom) {
                for c in c0..c1 {
                    set(self, (r1 - 1, c), BOTTOM);
                    set(self, (r0, c0), BOTTOM);
                    if r1 < rows {
                        set(self, (r1, c), TOP);
                    }
                }
            }
            if edges.contains(left) {
                for r in r0..r1 {
                    set(self, (r, c0), LEFT);
                    if c0 > 0 {
                        set(self, (r, c0 - 1), RIGHT);
                    }
                }
            }
            if edges.contains(right) {
                for r in r0..r1 {
                    set(self, (r, c1 - 1), RIGHT);
                    set(self, (r0, c0), RIGHT);
                    if c1 < cols {
                        set(self, (r, c1), LEFT);
                    }
                }
            }
            for (edge, which) in [(Edges::DIAGONAL_DOWN, 0), (Edges::DIAGONAL_UP, 1)] {
                if edges.contains(edge)
                    && let Some(cell) = self.cell_mut((r0, c0))
                    && cell.diagonals[which] != line
                {
                    cell.diagonals[which] = line;
                    changed.set(true);
                }
            }
        }
        changed.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SlideLook, TableStyle};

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

    fn red() -> Outline {
        Outline::new([0xff, 0, 0, 0xff], 25_400)
    }

    #[test]
    fn a_style_line_shows_once_per_edge_and_none_hides_it() {
        let mut t = table(2, 2);
        let grid = t.edge_grid();
        // The style draws white lines everywhere.
        assert!(grid.horizontal(1, 0).unwrap().is_some());
        assert!(grid.vertical(0, 1).unwrap().is_some());
        // Every grid line is one run (the header's thick line aside).
        let runs = grid.segments();
        assert!(runs.iter().filter(|s| !s.horizontal).count() <= 3);
        drop(grid);
        // "No line" between the two columns of row 1 hides it.
        assert!(t.set_borders(CellRange::new((1, 0), (1, 1)), Edges::INSIDE_V, None));
        let grid = t.edge_grid();
        assert_eq!(grid.vertical(1, 1), Some(None));
        assert!(grid.vertical(0, 1).unwrap().is_some());
        // Both cells carry it.
        drop(grid);
        assert!(t.cell((1, 0)).unwrap().own_borders[RIGHT]);
        assert!(t.cell((1, 1)).unwrap().own_borders[LEFT]);
    }

    #[test]
    fn outside_and_inside_edges_are_written_on_both_cells() {
        let mut t = table(3, 3);
        let range = CellRange::new((1, 1), (2, 2));
        assert!(t.set_borders(range, Edges::OUTSIDE, Some(red())));
        // The cells next to the range got the matching side.
        assert_eq!(t.cell((0, 1)).unwrap().borders[BOTTOM], Some(red()));
        assert_eq!(t.cell((1, 0)).unwrap().borders[RIGHT], Some(red()));
        assert_eq!(t.cell((1, 1)).unwrap().borders[TOP], Some(red()));
        assert_eq!(t.cell((2, 2)).unwrap().borders[BOTTOM], Some(red()));
        // The inside of the range is untouched.
        assert_ne!(t.cell((1, 1)).unwrap().borders[RIGHT], Some(red()));
        assert!(!t.set_borders(range, Edges::OUTSIDE, Some(red())));
        assert!(t.set_borders(range, Edges::INSIDE, Some(red())));
        assert_eq!(t.cell((1, 1)).unwrap().borders[RIGHT], Some(red()));
        assert_eq!(t.cell((1, 2)).unwrap().borders[LEFT], Some(red()));
        assert_eq!(t.cell((1, 1)).unwrap().borders[BOTTOM], Some(red()));
        assert_eq!(t.cell((2, 1)).unwrap().borders[TOP], Some(red()));
        assert_eq!(
            t.edge_state(range, EdgeKind::Top),
            Some(EdgeState::Line(red()))
        );
        assert_eq!(
            t.edge_state(range, EdgeKind::InsideH),
            Some(EdgeState::Line(red()))
        );
    }

    #[test]
    fn the_state_of_a_selection_says_none_all_or_mixed() {
        let mut t = table(3, 3);
        let all = CellRange::new((0, 0), (2, 2));
        assert!(t.set_borders(all, Edges::EVERY, None));
        for kind in EdgeKind::ALL {
            assert_eq!(t.edge_state(all, kind), Some(EdgeState::NoLine), "{kind:?}");
        }
        assert!(t.set_borders(CellRange::new((0, 0), (0, 0)), Edges::TOP, Some(red())));
        assert_eq!(t.edge_state(all, EdgeKind::Top), Some(EdgeState::Mixed));
        // One cell has no lines between cells.
        let one = CellRange::new((1, 1), (1, 1));
        assert_eq!(t.edge_state(one, EdgeKind::InsideH), None);
        assert_eq!(t.edge_state(one, EdgeKind::InsideV), None);
        assert!(t.set_borders(one, Edges::DIAGONAL_DOWN, Some(red())));
        assert_eq!(
            t.edge_state(one, EdgeKind::DiagonalDown),
            Some(EdgeState::Line(red()))
        );
        assert_eq!(
            t.edge_state(all, EdgeKind::DiagonalDown),
            Some(EdgeState::Mixed)
        );
        assert_eq!(
            t.edge_state(all, EdgeKind::DiagonalUp),
            Some(EdgeState::NoLine)
        );
    }

    #[test]
    fn a_merged_cell_has_the_edges_of_its_area() {
        let mut t = table(3, 3);
        assert!(t.merge(CellRange::new((0, 0), (1, 1))));
        // Its right edge goes on the cells along it, covered ones too, and
        // on the neighbours.
        assert!(t.set_borders(CellRange::new((0, 0), (0, 0)), Edges::RIGHT, Some(red())));
        for r in 0..2 {
            assert_eq!(t.cell((r, 1)).unwrap().borders[RIGHT], Some(red()), "{r}");
            assert_eq!(t.cell((r, 2)).unwrap().borders[LEFT], Some(red()), "{r}");
        }
        assert_eq!(t.cell((0, 0)).unwrap().borders[RIGHT], Some(red()));
        let grid = t.edge_grid();
        // Inside the merged area there is no edge.
        assert_eq!(grid.vertical(0, 1), None);
        assert_eq!(grid.horizontal(1, 0), None);
        assert_eq!(grid.vertical(0, 2), Some(Some(red())));
        // One run for both rows.
        let runs: Vec<_> = grid
            .segments()
            .into_iter()
            .filter(|s| s.outline == red())
            .collect();
        assert_eq!(runs.len(), 1);
        assert_eq!((runs[0].from, runs[0].to), (0, 2));
    }

    #[test]
    fn a_covered_cells_own_side_counts_on_the_areas_edge() {
        // As PowerPoint writes it: the right line only on the covered cell.
        let mut t = table(1, 2);
        assert!(t.merge(CellRange::new((0, 0), (0, 1))));
        t.cell_mut((0, 1)).unwrap().own_borders[RIGHT] = true;
        t.cell_mut((0, 1)).unwrap().borders[RIGHT] = Some(red());
        let grid = t.edge_grid();
        assert_eq!(grid.vertical(0, 2), Some(Some(red())));
    }

    #[test]
    fn where_both_cells_set_a_line_the_later_one_wins() {
        let mut t = table(1, 2);
        let blue = Outline::new([0, 0, 0xff, 0xff], 12_700);
        for (at, side, line) in [((0, 0), RIGHT, red()), ((0, 1), LEFT, blue)] {
            let cell = t.cell_mut(at).unwrap();
            cell.own_borders[side] = true;
            cell.borders[side] = Some(line);
        }
        assert_eq!(t.edge_grid().vertical(0, 1), Some(Some(blue)));
    }

    #[test]
    fn dashes_run_on_across_cells() {
        let mut t = table(1, 4);
        let mut dashed = red();
        dashed.dash = crate::Dash::Dash;
        assert!(t.set_borders(CellRange::new((0, 0), (0, 3)), Edges::TOP, Some(dashed)));
        let runs: Vec<_> = t
            .edge_grid()
            .segments()
            .into_iter()
            .filter(|s| s.horizontal && s.outline == dashed)
            .collect();
        assert_eq!(runs.len(), 1);
        assert_eq!((runs[0].line, runs[0].from, runs[0].to), (0, 0, 4));
    }
}
