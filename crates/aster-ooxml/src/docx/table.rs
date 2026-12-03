//! Tables: structure, grid, and the borders, shading and margins of each
//! cell with the table style, the table and the cell added up.

use std::sync::Arc;

use aster_writer::{
    Align, Block, Border, Cell, CellAlign, CellMerge, CellTrack, CellValues, CellWas, GridWas,
    Rgba, Row, RowExWas, RowHeight, RowShape, RowWas, StyleKind, Table, TableProps, TableTrack,
    TableWas, Twips, VMerge,
};

use super::body::change_of;
use super::dom::{Node, flatten};
use super::props::{
    Env, Sides, finalize_para, finalize_run, merge_sides, parse_border, parse_sides, shading_of,
};
use super::styles::{Cond, CondFormat, final_sides};
use super::{PartState, Reader};

/// Tables inside tables are read this deep.
const MAX_TABLE_DEPTH: usize = 12;
/// Grid columns, and cells in a row, that are read.
const MAX_COLUMNS: usize = 4_096;
/// A column's width when nothing says.
const DEFAULT_COLUMN: Twips = 1_440;

/// `tblBorders`: the outer sides and the lines between cells.
#[derive(Clone, Debug, Default)]
pub struct TblBorders {
    pub sides: Sides,
    pub inside_h: Option<Option<Border>>,
    pub inside_v: Option<Option<Border>>,
}

impl TblBorders {
    pub fn merge(&mut self, upper: &TblBorders) {
        merge_sides(&mut self.sides, &upper.sides);
        if upper.inside_h.is_some() {
            self.inside_h = upper.inside_h;
        }
        if upper.inside_v.is_some() {
            self.inside_v = upper.inside_v;
        }
    }

    /// What these borders give a cell at this place in the table.
    fn for_cell(&self, first_row: bool, last_row: bool, first_col: bool, last_col: bool) -> Sides {
        [
            if first_col {
                self.sides[0]
            } else {
                self.inside_v
            },
            if first_row {
                self.sides[1]
            } else {
                self.inside_h
            },
            if last_col {
                self.sides[2]
            } else {
                self.inside_v
            },
            if last_row {
                self.sides[3]
            } else {
                self.inside_h
            },
        ]
    }
}

pub fn parse_tbl_borders(node: &Node<'_>, env: &Env) -> TblBorders {
    TblBorders {
        sides: parse_sides(node, env),
        inside_h: node.child("insideH").and_then(|b| parse_border(b, env)),
        inside_v: node.child("insideV").and_then(|b| parse_border(b, env)),
    }
}

pub fn parse_tc_borders(node: &Node<'_>, env: &Env) -> Sides {
    parse_sides(node, env)
}

/// `tblCellMar` or `tcMar`: left, top, right, bottom.
pub fn parse_cell_margins(node: &Node<'_>) -> [Option<Twips>; 4] {
    let mut out = [None; 4];
    for c in &node.children {
        let at = match c.local() {
            b"left" | b"start" => 0,
            b"top" => 1,
            b"right" | b"end" => 2,
            b"bottom" => 3,
            _ => continue,
        };
        if let Some(w) = c.int("w") {
            out[at] = Some(w.clamp(0, 31_680) as Twips);
        }
    }
    out
}

/// Which parts of a table style a table asks for (`tblLook`).
#[derive(Clone, Copy)]
struct Look {
    first_row: bool,
    last_row: bool,
    first_col: bool,
    last_col: bool,
    no_h_band: bool,
    no_v_band: bool,
}

fn parse_look(node: Option<&Node<'_>>) -> Look {
    // Word's default: 04A0.
    let mut look = Look {
        first_row: true,
        last_row: false,
        first_col: true,
        last_col: false,
        no_h_band: false,
        no_v_band: true,
    };
    let Some(node) = node else {
        return look;
    };
    if let Some(bits) = node
        .attr("val")
        .and_then(|v| u32::from_str_radix(v.trim(), 16).ok())
    {
        look = Look {
            first_row: bits & 0x20 != 0,
            last_row: bits & 0x40 != 0,
            first_col: bits & 0x80 != 0,
            last_col: bits & 0x100 != 0,
            no_h_band: bits & 0x200 != 0,
            no_v_band: bits & 0x400 != 0,
        };
    }
    let flag = |name: &str, slot: &mut bool| {
        if let Some(v) = node.attr(name) {
            *slot = matches!(v.trim(), "1" | "true" | "on");
        }
    };
    flag("firstRow", &mut look.first_row);
    flag("lastRow", &mut look.last_row);
    flag("firstColumn", &mut look.first_col);
    flag("lastColumn", &mut look.last_col);
    flag("noHBand", &mut look.no_h_band);
    flag("noVBand", &mut look.no_v_band);
    look
}

struct RawCell<'n, 'a> {
    node: &'n Node<'a>,
    range: std::ops::Range<usize>,
    span: u32,
    merge: VMerge,
    width: Option<Twips>,
    col: usize,
    /// Bookmark markers between the rows or cells before this one.
    lead: Vec<&'n Node<'a>>,
}

struct RawRow<'n, 'a> {
    node: &'n Node<'a>,
    before: u32,
    after: u32,
    cells: Vec<RawCell<'n, 'a>>,
    /// The cells a tracked merge or split replaced: extra cells with
    /// `w:cellDel` that follow the cells that fill the grid (see
    /// `aster_writer::RowShape`).
    shadow: Vec<RawCell<'n, 'a>>,
}

fn is_container(node: &Node<'_>) -> bool {
    matches!(node.local(), b"sdt" | b"customXml" | b"smartTag")
}

impl Reader<'_> {
    pub(super) fn table(&mut self, node: &Node<'_>, part: &mut PartState) -> Option<Table> {
        if part.depth >= MAX_TABLE_DEPTH {
            return None;
        }
        let tbl_pr = node.child("tblPr");
        let (mut props, own_borders, own_margins, style_name) = self.tbl_props(tbl_pr);
        let look = parse_look(tbl_pr.and_then(|pr| pr.child("tblLook")));
        let style = style_name
            .as_deref()
            .and_then(|id| self.styles.index_of(id))
            .filter(|&i| self.styles.raw[i].kind == StyleKind::Table)
            .or_else(|| {
                self.styles
                    .raw
                    .iter()
                    .position(|s| s.kind == StyleKind::Table && s.default)
            });

        // Structure.
        let mut items = Vec::new();
        flatten(&node.children, &is_container, &mut items);
        let mut rows: Vec<RawRow<'_, '_>> = Vec::new();
        let declared = node
            .child("tblGrid")
            .map_or(0, |g| g.each("gridCol").take(MAX_COLUMNS).count());
        // Bookmark markers between rows, then between cells, wait for the
        // next cell.
        let mut waiting: Vec<&Node<'_>> = Vec::new();
        for item in &items {
            if matches!(item.node.local(), b"bookmarkStart" | b"bookmarkEnd") {
                waiting.push(item.node);
                continue;
            }
            if !item.node.is("tr") {
                continue;
            }
            let tr = item.node;
            let mut row = RawRow {
                node: tr,
                before: 0,
                after: 0,
                cells: Vec::new(),
                shadow: Vec::new(),
            };
            if let Some(pr) = tr.child("trPr") {
                row.before = pr
                    .child("gridBefore")
                    .and_then(Node::val)
                    .and_then(|v| v.trim().parse::<i64>().ok())
                    .map_or(0, |v| v.clamp(0, MAX_COLUMNS as i64) as u32);
                row.after = pr
                    .child("gridAfter")
                    .and_then(Node::val)
                    .and_then(|v| v.trim().parse::<i64>().ok())
                    .map_or(0, |v| v.clamp(0, MAX_COLUMNS as i64) as u32);
            }
            let mut cells = Vec::new();
            flatten(&tr.children, &is_container, &mut cells);
            let mut col = row.before as usize;
            let mut shadow_col = row.before as usize;
            let mut seen = 0usize;
            for cell in &cells {
                if matches!(cell.node.local(), b"bookmarkStart" | b"bookmarkEnd") {
                    if waiting.len() < 1024 {
                        waiting.push(cell.node);
                    }
                    continue;
                }
                if !cell.node.is("tc") {
                    continue;
                }
                seen += 1;
                if seen > MAX_COLUMNS * 2 {
                    break;
                }
                let tc = cell.node;
                let pr = tc.child("tcPr");
                // Cells after the ones that fill the grid and that are
                // marked deleted are the cells a merge or split replaced.
                let shadowed = declared > 0
                    && !row.cells.is_empty()
                    && col + row.after as usize >= declared
                    && pr.is_some_and(|p| p.child("cellDel").is_some());
                if row.cells.len() >= MAX_COLUMNS && !shadowed {
                    break;
                }
                let span = pr
                    .and_then(|p| p.child("gridSpan"))
                    .and_then(Node::val)
                    .and_then(|v| v.trim().parse::<i64>().ok())
                    .map_or(1, |v| v.clamp(1, 256) as u32);
                let merge = match pr.and_then(|p| p.child("vMerge")) {
                    None => VMerge::None,
                    Some(m) => match m.val().as_deref() {
                        Some("restart") => VMerge::Start,
                        _ => VMerge::Continue,
                    },
                };
                let width = pr
                    .and_then(|p| p.child("tcW"))
                    .filter(|w| matches!(w.attr("type").as_deref(), None | Some("dxa")))
                    .and_then(|w| w.int("w"))
                    .filter(|w| *w > 0)
                    .map(|w| w.min(1_000_000) as Twips);
                if shadowed {
                    row.shadow.push(RawCell {
                        node: tc,
                        range: tc.range(),
                        span,
                        merge,
                        width,
                        col: shadow_col,
                        lead: Vec::new(),
                    });
                    shadow_col += span as usize;
                    continue;
                }
                row.cells.push(RawCell {
                    node: tc,
                    range: tc.range(),
                    span,
                    merge,
                    width,
                    col,
                    lead: std::mem::take(&mut waiting),
                });
                col += span as usize;
            }
            rows.push(row);
        }

        // The grid: the file's, widened with what the cells say where a row
        // needs more columns than it has.
        let mut columns: Vec<Twips> = node
            .child("tblGrid")
            .map(|g| {
                g.each("gridCol")
                    .take(MAX_COLUMNS)
                    .map(|c| {
                        c.int("w")
                            .map_or(DEFAULT_COLUMN, |w| w.clamp(0, 1_000_000) as Twips)
                    })
                    .collect()
            })
            .unwrap_or_default();
        let needed = rows
            .iter()
            .map(|r| {
                let cells_end = r
                    .cells
                    .last()
                    .map_or(r.before as usize, |c| c.col + c.span as usize);
                cells_end + r.after as usize
            })
            .max()
            .unwrap_or(0)
            .min(MAX_COLUMNS);
        if columns.len() < needed {
            let have = columns.len();
            let mut widths: Vec<Option<Twips>> = vec![None; needed];
            for row in &rows {
                for cell in &row.cells {
                    let Some(w) = cell.width else { continue };
                    let span = cell.span as usize;
                    let end = (cell.col + span).min(needed);
                    for (j, slot) in widths.iter_mut().enumerate().take(end).skip(cell.col) {
                        if j >= have && (span == 1 || slot.is_none()) {
                            *slot = Some(w / span as Twips);
                        }
                    }
                }
            }
            for width in widths.into_iter().skip(have) {
                columns.push(width.unwrap_or(DEFAULT_COLUMN));
            }
        }
        let grid = columns.len();

        // Table-wide style layers and margins.
        let whole = style.map(|s| self.styles.table_format(s, 0));
        let margins = final_margins(whole.as_ref(), props.cell_margins, &own_margins);
        props.cell_margins = margins;

        // Tracked changes of the table's properties and grid.
        let mut table_track = TableTrack::default();
        let mut old_table: Option<(TblBorders, TableProps)> = None;
        if let Some(change) = tbl_pr.and_then(|pr| pr.child("tblPrChange")) {
            let (mut old, old_own, old_margins, _) = self.tbl_props(change.child("tblPr"));
            old.cell_margins = final_margins(whole.as_ref(), old.cell_margins, &old_margins);
            table_track.was = Some(Arc::new(TableWas {
                change: Arc::new(change_of(change, false)),
                props: old.clone(),
                borders: Vec::new(),
                rejected: false,
            }));
            old_table = Some((old_own, old));
        }
        if let Some(change) = node.child("tblGrid").and_then(|g| g.child("tblGridChange")) {
            table_track.grid_was = Some(Arc::new(GridWas {
                change: Arc::new(change_of(change, false)),
                columns: change
                    .child("tblGrid")
                    .map(|g| {
                        g.each("gridCol")
                            .take(MAX_COLUMNS)
                            .map(|c| {
                                c.int("w")
                                    .map_or(DEFAULT_COLUMN, |w| w.clamp(0, 1_000_000) as Twips)
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
                rejected: false,
            }));
        }
        let mut old_cell_borders: Vec<[Option<Border>; 4]> = Vec::new();

        // How far down each merged cell goes, for its bottom edge.
        let row_count = rows.len();
        let merged_down = |view: &[Vec<&RawCell<'_, '_>>]| -> Vec<Vec<usize>> {
            let mut merged_to: Vec<Vec<usize>> = view
                .iter()
                .enumerate()
                .map(|(r, cells)| vec![r; cells.len()])
                .collect();
            for r in (0..view.len()).rev() {
                for c in 0..view[r].len() {
                    let (col, span) = (view[r][c].col, view[r][c].span);
                    if r + 1 < view.len()
                        && let Some(below) = view[r + 1].iter().position(|b| {
                            b.col == col && b.span == span && b.merge == VMerge::Continue
                        })
                    {
                        merged_to[r][c] = merged_to[r + 1][below];
                    }
                }
            }
            merged_to
        };
        let current: Vec<Vec<&RawCell<'_, '_>>> =
            rows.iter().map(|row| row.cells.iter().collect()).collect();
        let merged_to = merged_down(&current);
        // The cells the rows had before a tracked merge or split.
        let old_grid = table_track
            .grid_was
            .as_ref()
            .map_or(grid, |w| w.columns.len());
        let merged_to_old = if rows.iter().any(|r| !r.shadow.is_empty()) {
            let view: Vec<Vec<&RawCell<'_, '_>>> = rows
                .iter()
                .map(|row| {
                    if row.shadow.is_empty() {
                        row.cells.iter().collect()
                    } else {
                        row.shadow.iter().collect()
                    }
                })
                .collect();
            merged_down(&view)
        } else {
            Vec::new()
        };

        part.depth += 1;
        let mut out_rows = Vec::with_capacity(row_count);
        for (r, row) in rows.iter().enumerate() {
            let mut out = Row {
                cells: Vec::with_capacity(row.cells.len()),
                grid_before: row.before,
                grid_after: row.after,
                source: Some(row.node.range()),
                ..Row::default()
            };
            if let Some(pr) = row.node.child("trPr") {
                out.header = pr.toggle("tblHeader").unwrap_or(false);
                out.cant_split = pr.toggle("cantSplit").unwrap_or(false);
                for (name, slot) in [("ins", &mut out.inserted), ("del", &mut out.deleted)] {
                    if let Some(node) = pr.child(name) {
                        *slot = Some(Arc::new(change_of(node, false)));
                    }
                }
                out.height = row_height(pr);
                if let Some(change) = pr.child("trPrChange") {
                    let old = change.child("trPr");
                    out.track.was = Some(Arc::new(RowWas {
                        change: Arc::new(change_of(change, false)),
                        height: old.map_or(RowHeight::Auto, row_height),
                        header: old.and_then(|o| o.toggle("tblHeader")).unwrap_or(false),
                        cant_split: old.and_then(|o| o.toggle("cantSplit")).unwrap_or(false),
                        grid_before: old.map_or(0, |o| grid_skip(o, "gridBefore")),
                        grid_after: old.map_or(0, |o| grid_skip(o, "gridAfter")),
                        rejected: false,
                    }));
                }
            }
            if let Some(change) = row
                .node
                .child("tblPrEx")
                .and_then(|ex| ex.child("tblPrExChange"))
            {
                out.track.ex_was = Some(Arc::new(RowExWas {
                    change: Arc::new(change_of(change, false)),
                    rejected: false,
                }));
            }
            let count = row.cells.len();
            let shadow_count = row.shadow.len();
            let mut shadow_cells: Vec<Cell> = Vec::new();
            let mut shadow_change: Option<Arc<aster_writer::Change>> = None;
            let both = row
                .cells
                .iter()
                .map(|cell| (cell, false))
                .chain(row.shadow.iter().map(|cell| (cell, true)));
            for (c, (cell, is_shadow)) in both.enumerate() {
                let first_row = r == 0;
                let (c, n) = if is_shadow {
                    (c - count, shadow_count)
                } else {
                    (c, count)
                };
                let last_row = if is_shadow {
                    merged_to_old[r][c] + 1 == row_count
                } else {
                    merged_to[r][c] + 1 == row_count
                };
                let first_col = cell.col == 0;
                let last_col =
                    cell.col + cell.span as usize >= if is_shadow { old_grid } else { grid };
                let mask = cond_mask(&look, r, row_count, c, n);
                let format = style.map(|s| self.cell_format(s, mask));
                let layer = style.map(|s| self.cell_layer(s, mask));
                let cf = format.as_deref();
                let pr = cell.node.child("tcPr");

                let at = (first_row, last_row, first_col, last_col);
                let now = self.cell_values(cf, &own_borders, margins, &own_margins, at, pr);
                if let Some((old_own, _)) = old_table.as_ref().filter(|_| !is_shadow) {
                    old_cell_borders.push(
                        self.cell_values(cf, old_own, margins, &own_margins, at, pr)
                            .borders,
                    );
                }
                let mut track = CellTrack::default();
                if let Some(pr) = pr {
                    track.inserted = pr.child("cellIns").map(|n| Arc::new(change_of(n, false)));
                    track.deleted = pr.child("cellDel").map(|n| Arc::new(change_of(n, false)));
                    if is_shadow {
                        shadow_change = shadow_change.or_else(|| track.deleted.clone());
                    }
                    track.merged = pr.child("cellMerge").map(|n| {
                        Arc::new(CellMerge {
                            change: Arc::new(change_of(n, false)),
                            now: annotation_merge(n.attr("vMerge").as_deref()),
                            original: annotation_merge(n.attr("vMergeOrig").as_deref()),
                            rejected: false,
                        })
                    });
                    if let Some(change) = pr.child("tcPrChange") {
                        let old = change.child("tcPr");
                        let values =
                            self.cell_values(cf, &own_borders, margins, &own_margins, at, old);
                        track.was = Some(Arc::new(CellWas {
                            change: Arc::new(change_of(change, false)),
                            values: CellValues {
                                span: old.map_or(1, grid_span),
                                merge: old.map_or(VMerge::None, merge_of),
                                borders: values.borders,
                                shading: values.shading,
                                margins: values.margins,
                                align: values.align,
                                width: old.and_then(width_of),
                            },
                            rejected: false,
                        }));
                    }
                }

                if is_shadow {
                    // What the file says of such a cell is the record's;
                    // the deletion stays, as the file has it.
                    track = CellTrack {
                        deleted: track.deleted.clone(),
                        ..CellTrack::default()
                    };
                }
                let previous = std::mem::replace(&mut part.cell, format.clone());
                for node in &cell.lead {
                    self.wait_for_paragraph(node);
                }
                let mut blocks = self.blocks(&cell.node.children, part);
                part.cell = previous;
                if blocks.is_empty() {
                    blocks.push(Block::paragraph(self.empty_paragraph(part)));
                }
                let built = Cell {
                    blocks,
                    span: cell.span,
                    merge: cell.merge,
                    borders: now.borders,
                    shading: now.shading,
                    margins: now.margins,
                    align: now.align,
                    layer,
                    track,
                    source: Some(cell.range.clone()),
                    direction: cell
                        .node
                        .child("tcPr")
                        .and_then(|p| p.child("textDirection"))
                        .and_then(Node::val)
                        .map_or(aster_writer::TextDir::Horizontal, |v| {
                            aster_writer::TextDir::from_cell(&v)
                        }),
                };
                if is_shadow {
                    shadow_cells.push(built);
                } else {
                    out.cells.push(built);
                }
            }
            if let Some(change) = shadow_change {
                let end = row.shadow.last().map_or(0, |s| s.col + s.span as usize);
                out.track.shape = Some(Arc::new(RowShape {
                    change,
                    cells: shadow_cells,
                    grid_before: row.before,
                    grid_after: old_grid.saturating_sub(end) as u32,
                    grid: table_track
                        .grid_was
                        .as_ref()
                        .map_or_else(|| columns.clone(), |w| w.columns.clone()),
                    after: out.cells.iter().map(|c| c.blocks.clone()).collect(),
                    rejected: false,
                }));
            }
            out_rows.push(out);
        }
        if let Some(was) = &mut table_track.was
            && !old_cell_borders.is_empty()
        {
            Arc::make_mut(was).borders = old_cell_borders;
        }
        part.depth -= 1;
        Some(Table {
            columns,
            rows: out_rows,
            props,
            source: Some(node.range()),
            track: table_track,
        })
    }

    /// The table's own properties from its `tblPr` (or the old one of a
    /// `tblPrChange`): the properties the model holds, the table's own
    /// borders and margins, and the name of its style.
    fn tbl_props(
        &self,
        pr: Option<&Node<'_>>,
    ) -> (TableProps, TblBorders, [Option<Twips>; 4], Option<String>) {
        let mut props = TableProps::default();
        let mut own_borders = TblBorders::default();
        let mut own_margins = [None; 4];
        let mut style_name = None;
        if let Some(pr) = pr {
            style_name = pr.child("tblStyle").and_then(Node::val);
            props.style = style_name.as_deref().map(|s| self.env.intern(s));
            props.align = match pr.child("jc").and_then(Node::val).as_deref() {
                Some("center") => Align::Center,
                Some("right" | "end") => Align::Right,
                _ => Align::Left,
            };
            props.indent = pr
                .child("tblInd")
                .and_then(|n| n.int("w"))
                .map_or(0, |w| w.clamp(-100_000, 100_000) as Twips);
            props.fixed_layout = pr
                .child("tblLayout")
                .and_then(|l| l.attr("type"))
                .as_deref()
                == Some("fixed");
            if let Some(b) = pr.child("tblBorders") {
                own_borders = parse_tbl_borders(b, &self.env);
            }
            if let Some(m) = pr.child("tblCellMar") {
                own_margins = parse_cell_margins(m);
            }
        }
        (props, own_borders, own_margins, style_name)
    }

    /// The borders, shading, margins and alignment of a cell: what the table
    /// style (`cf`), the table (`own_borders`, `table_margins`) and the
    /// cell's own `tcPr` (`pr`) add up to. `at` says where the cell is: first
    /// row, last row, first column, last column.
    fn cell_values(
        &self,
        cf: Option<&CondFormat>,
        own_borders: &TblBorders,
        table_margins: [Twips; 4],
        own_margins: &[Option<Twips>; 4],
        at: (bool, bool, bool, bool),
        pr: Option<&Node<'_>>,
    ) -> NowValues {
        let (first_row, last_row, first_col, last_col) = at;
        // Borders: table style, table, cell; none/nil overrides.
        let mut layers: Sides = [None; 4];
        if let Some(cf) = cf {
            merge_sides(
                &mut layers,
                &cf.borders
                    .for_cell(first_row, last_row, first_col, last_col),
            );
            merge_sides(&mut layers, &cf.cell_borders);
        }
        merge_sides(
            &mut layers,
            &own_borders.for_cell(first_row, last_row, first_col, last_col),
        );
        if let Some(b) = pr.and_then(|p| p.child("tcBorders")) {
            merge_sides(&mut layers, &parse_tc_borders(b, &self.env));
        }
        let borders = final_sides(&layers);

        let mut shading: Option<Option<Rgba>> = cf.and_then(|f| f.shading);
        if let Some(s) = pr
            .and_then(|p| p.child("shd"))
            .and_then(|s| shading_of(s, &self.env))
        {
            shading = Some(s);
        }

        let mut margins = table_margins;
        if let Some(cf) = cf {
            for i in 0..4 {
                if let (Some(s), None) = (cf.margins[i], own_margins[i]) {
                    margins[i] = s;
                }
            }
        }
        if let Some(m) = pr.and_then(|p| p.child("tcMar")) {
            for (slot, v) in margins.iter_mut().zip(parse_cell_margins(m)) {
                if let Some(v) = v {
                    *slot = v;
                }
            }
        }
        let align = match pr
            .and_then(|p| p.child("vAlign"))
            .and_then(Node::val)
            .as_deref()
        {
            Some("center") => CellAlign::Center,
            Some("bottom") => CellAlign::Bottom,
            _ => CellAlign::Top,
        };
        NowValues {
            borders,
            shading: shading.flatten(),
            margins,
            align,
        }
    }

    /// What the table style gives the paragraphs of a cell, final, kept for
    /// the cells that have the same.
    fn cell_layer(&mut self, style: usize, mask: u16) -> Arc<aster_writer::CellLayer> {
        if let Some(found) = self.cell_layers.get(&(style, mask)) {
            return found.clone();
        }
        let format = self.cell_format(style, mask);
        let styles = &self.styles;
        let run = finalize_run(&[&styles.defaults_run, &format.run]);
        let mut lower = styles.defaults_para.clone();
        lower.merge(&format.para);
        let layer = Arc::new(aster_writer::CellLayer {
            para: finalize_para(&lower, run.size, 240),
            run,
        });
        self.cell_layers.insert((style, mask), layer.clone());
        layer
    }

    /// The table style's formats for a cell, kept for the cells that have
    /// the same.
    fn cell_format(&mut self, style: usize, mask: u16) -> Arc<CondFormat> {
        if let Some(found) = self.cell_formats.get(&(style, mask)) {
            return found.clone();
        }
        let format = Arc::new(self.styles.table_format(style, mask));
        self.cell_formats.insert((style, mask), format.clone());
        format
    }
}

/// What a cell's properties add up to.
struct NowValues {
    borders: [Option<Border>; 4],
    shading: Option<Rgba>,
    margins: [Twips; 4],
    align: CellAlign,
}

/// The table margins with what the table style and the table's own
/// `tblCellMar` say.
fn final_margins(
    whole: Option<&CondFormat>,
    default: [Twips; 4],
    own: &[Option<Twips>; 4],
) -> [Twips; 4] {
    let mut margins = default;
    if let Some(whole) = whole {
        for (m, s) in margins.iter_mut().zip(&whole.margins) {
            if let Some(s) = s {
                *m = *s;
            }
        }
    }
    for (m, s) in margins.iter_mut().zip(own) {
        if let Some(s) = s {
            *m = *s;
        }
    }
    margins
}

/// A row's height from its `trPr`.
fn row_height(pr: &Node<'_>) -> RowHeight {
    let Some(h) = pr.child("trHeight") else {
        return RowHeight::Auto;
    };
    let value = h.int("val").unwrap_or(0).clamp(0, 1_000_000) as Twips;
    match h.attr("hRule").as_deref() {
        Some("exact") => RowHeight::Exactly(value),
        Some("auto") => RowHeight::Auto,
        _ if value > 0 => RowHeight::AtLeast(value),
        _ => RowHeight::Auto,
    }
}

/// `gridBefore` or `gridAfter` of a `trPr`.
fn grid_skip(pr: &Node<'_>, name: &str) -> u32 {
    pr.child(name)
        .and_then(Node::val)
        .and_then(|v| v.trim().parse::<i64>().ok())
        .map_or(0, |v| v.clamp(0, MAX_COLUMNS as i64) as u32)
}

fn grid_span(pr: &Node<'_>) -> u32 {
    pr.child("gridSpan")
        .and_then(Node::val)
        .and_then(|v| v.trim().parse::<i64>().ok())
        .map_or(1, |v| v.clamp(1, 256) as u32)
}

fn merge_of(pr: &Node<'_>) -> VMerge {
    match pr.child("vMerge") {
        None => VMerge::None,
        Some(m) => match m.val().as_deref() {
            Some("restart") => VMerge::Start,
            _ => VMerge::Continue,
        },
    }
}

/// `rest` and `cont` of `w:cellMerge`.
fn annotation_merge(value: Option<&str>) -> VMerge {
    match value.map(str::trim) {
        Some("rest") => VMerge::Start,
        Some("cont") => VMerge::Continue,
        _ => VMerge::None,
    }
}

/// A cell's width in twips from its `tcPr`.
fn width_of(pr: &Node<'_>) -> Option<Twips> {
    pr.child("tcW")
        .filter(|w| matches!(w.attr("type").as_deref(), None | Some("dxa")))
        .and_then(|w| w.int("w"))
        .filter(|w| *w > 0)
        .map(|w| w.min(1_000_000) as Twips)
}

/// Which conditional formats a cell has: the bits of [`Cond`].
fn cond_mask(look: &Look, row: usize, rows: usize, cell: usize, cells: usize) -> u16 {
    let mut mask = 0;
    let first_row = look.first_row && row == 0;
    let last_row = look.last_row && row + 1 == rows && rows > 1;
    let first_col = look.first_col && cell == 0;
    let last_col = look.last_col && cell + 1 == cells && cells > 1;
    if first_row {
        mask |= Cond::FirstRow.bit();
    }
    if last_row {
        mask |= Cond::LastRow.bit();
    }
    if first_col {
        mask |= Cond::FirstCol.bit();
    }
    if last_col {
        mask |= Cond::LastCol.bit();
    }
    if !look.no_h_band && !first_row && !last_row {
        let at = row - usize::from(look.first_row);
        mask |= if at.is_multiple_of(2) {
            Cond::Band1Horz
        } else {
            Cond::Band2Horz
        }
        .bit();
    }
    if !look.no_v_band && !first_col && !last_col {
        let at = cell - usize::from(look.first_col);
        mask |= if at.is_multiple_of(2) {
            Cond::Band1Vert
        } else {
            Cond::Band2Vert
        }
        .bit();
    }
    if first_row && first_col {
        mask |= Cond::NwCell.bit();
    }
    if first_row && last_col {
        mask |= Cond::NeCell.bit();
    }
    if last_row && first_col {
        mask |= Cond::SwCell.bit();
    }
    if last_row && last_col {
        mask |= Cond::SeCell.bit();
    }
    mask
}
