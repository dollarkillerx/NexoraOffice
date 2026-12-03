//! Table styles: what the model knows of them, and how a table follows a
//! change of its style or of its look switches.
//!
//! The model keeps final values: a cell's borders, shading and margins and
//! the layer its paragraphs get are what the table style, the table's own
//! properties and the cell's own add up to. The style definitions stay with
//! whoever read the file, behind [`TableStyles`]: given a style, the look
//! switches ([`TableLook`]) and where a cell is, it says what the style and
//! the table's own lines and margins ([`TableOwn`]) give that cell. The model
//! does not say which values a cell sets itself; it is told by comparing:
//! where a cell has what the old style gave it, it follows the new style,
//! otherwise it keeps what it has ([`refit_table`]). A cell that sets itself
//! what the old style gave it follows the new one as well; nothing in the
//! file tells the two apart without keeping a copy of every `tcPr`.
//!
//! A document made here has no table styles ([`Document::table_styles`] is
//! empty): nothing is offered and nothing follows.

use std::fmt;
use std::sync::Arc;

use crate::{Border, CellLayer, Rgba, Table, Twips, VMerge};

/// Which parts of a table style a table asks for (`w:tblLook`). The default
/// is Word's (`04A0`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableLook {
    pub first_row: bool,
    pub last_row: bool,
    pub first_col: bool,
    pub last_col: bool,
    /// Rows are not banded.
    pub no_h_band: bool,
    /// Columns are not banded.
    pub no_v_band: bool,
}

impl Default for TableLook {
    fn default() -> Self {
        Self::from_bits(0x04A0)
    }
}

impl TableLook {
    /// The switches of a `w:val` in hexadecimal, as Word writes it.
    pub const fn from_bits(bits: u32) -> Self {
        Self {
            first_row: bits & 0x20 != 0,
            last_row: bits & 0x40 != 0,
            first_col: bits & 0x80 != 0,
            last_col: bits & 0x100 != 0,
            no_h_band: bits & 0x200 != 0,
            no_v_band: bits & 0x400 != 0,
        }
    }

    pub const fn bits(&self) -> u32 {
        let mut bits = 0;
        if self.first_row {
            bits |= 0x20;
        }
        if self.last_row {
            bits |= 0x40;
        }
        if self.first_col {
            bits |= 0x80;
        }
        if self.last_col {
            bits |= 0x100;
        }
        if self.no_h_band {
            bits |= 0x200;
        }
        if self.no_v_band {
            bits |= 0x400;
        }
        bits
    }
}

/// Borders as a table or a style gives them: for each side, `None` for not
/// said, `Some(None)` for no line, `Some(Some(_))` for a line.
pub type Sides = [Option<Option<Border>>; 4];

/// The borders a table sets itself (`w:tblBorders`): left, top, right and
/// bottom, and the lines between rows and between columns.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct OwnBorders {
    pub sides: Sides,
    pub inside_h: Option<Option<Border>>,
    pub inside_v: Option<Option<Border>>,
}

impl OwnBorders {
    /// What these borders give a cell at this place: left, top, right,
    /// bottom.
    pub fn for_cell(&self, spot: &CellSpot) -> Sides {
        [
            if spot.first_col {
                self.sides[0]
            } else {
                self.inside_v
            },
            if spot.first_row {
                self.sides[1]
            } else {
                self.inside_h
            },
            if spot.last_col {
                self.sides[2]
            } else {
                self.inside_v
            },
            if spot.last_row {
                self.sides[3]
            } else {
                self.inside_h
            },
        ]
    }
}

/// What a table sets itself, over its style: its own lines and the margins
/// of its cells (`w:tblCellMar`: left, top, right, bottom).
///
/// Two tables are equal whatever this says: it is what the file's `tblPr`
/// said when the table was read (a table written from the model says its
/// lines and margins there, a table made here has none), not a property
/// that is edited.
#[derive(Clone, Debug, Default)]
pub struct TableOwn {
    pub borders: OwnBorders,
    pub margins: [Option<Twips>; 4],
}

impl PartialEq for TableOwn {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// Which values a cell sets itself in its `tcPr` (a side set to no line
/// included), over what the table style and the table give: such a value
/// does not follow a change of the table's style or look switches.
///
/// Two cells are equal whatever this says: it is where a value came from,
/// not a value (see [`TableOwn`]).
#[derive(Clone, Copy, Debug, Default)]
pub struct CellOwn {
    /// Left, top, right, bottom.
    pub borders: [bool; 4],
    pub shading: bool,
    /// Left, top, right, bottom.
    pub margins: [bool; 4],
}

impl PartialEq for CellOwn {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// Where a cell is in its table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellSpot {
    /// The row and the number of rows.
    pub row: usize,
    pub rows: usize,
    /// The index of the cell in its row and the number of cells there.
    pub cell: usize,
    pub cells: usize,
    /// For the borders: the cell touches the first row, the last row (where
    /// a vertically merged cell ends), the first column, the last column.
    pub first_row: bool,
    pub last_row: bool,
    pub first_col: bool,
    pub last_col: bool,
}

/// What a table style, with the table's own lines and margins, gives a cell.
#[derive(Clone, Debug, PartialEq)]
pub struct Styled {
    pub borders: [Option<Border>; 4],
    pub shading: Option<Rgba>,
    pub margins: [Twips; 4],
    pub layer: Option<Arc<CellLayer>>,
}

/// A table style to offer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableStyleInfo {
    pub id: Arc<str>,
    pub name: String,
}

/// What the format's reader knows of the table styles of a document: what
/// they give the cells. Their names and order are in the style sheet.
pub trait TableStyles: fmt::Debug + Send + Sync {
    /// The style a table without one has.
    fn default_style(&self) -> Option<Arc<str>>;

    /// The margins of a table's cells: the default ones with what the style
    /// (`None` or an unknown name for the default style) and the table say.
    fn table_margins(&self, style: Option<&str>, own: &TableOwn) -> [Twips; 4];

    /// What the style gives a cell at `spot` for the switches in `look`.
    /// `table_margins` are the margins of the table's cells
    /// ([`TableStyles::table_margins`]).
    fn cell(
        &self,
        style: Option<&str>,
        look: TableLook,
        spot: &CellSpot,
        own: &TableOwn,
        table_margins: [Twips; 4],
    ) -> Styled;
}

/// The table styles of a document; empty for one made here.
#[derive(Clone, Default)]
pub struct TableStyleSet(pub Option<Arc<dyn TableStyles>>);

impl fmt::Debug for TableStyleSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Some(_) => f.write_str("TableStyleSet(..)"),
            None => f.write_str("TableStyleSet(none)"),
        }
    }
}

/// Documents are equal whatever knows their table styles: two readings of
/// one file have different resolvers that say the same.
impl PartialEq for TableStyleSet {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl TableStyleSet {
    pub fn get(&self) -> Option<&dyn TableStyles> {
        self.0.as_deref()
    }
}

/// Where each cell of `table` is.
pub fn spots(table: &Table) -> Vec<Vec<CellSpot>> {
    let rows = table.rows.len();
    let grid = table.columns.len();
    // The first grid column of every cell.
    let cols: Vec<Vec<usize>> = table
        .rows
        .iter()
        .map(|row| {
            let mut at = row.grid_before as usize;
            row.cells
                .iter()
                .map(|cell| {
                    let c = at;
                    at += cell.span as usize;
                    c
                })
                .collect()
        })
        .collect();
    // How far down each merged cell goes.
    let mut to: Vec<Vec<usize>> = table
        .rows
        .iter()
        .enumerate()
        .map(|(r, row)| vec![r; row.cells.len()])
        .collect();
    for r in (0..rows).rev() {
        for c in 0..table.rows[r].cells.len() {
            let (col, span) = (cols[r][c], table.rows[r].cells[c].span);
            if r + 1 < rows
                && let Some(below) =
                    table.rows[r + 1]
                        .cells
                        .iter()
                        .enumerate()
                        .position(|(b, x)| {
                            cols[r + 1][b] == col && x.span == span && x.merge == VMerge::Continue
                        })
            {
                to[r][c] = to[r + 1][below];
            }
        }
    }
    table
        .rows
        .iter()
        .enumerate()
        .map(|(r, row)| {
            row.cells
                .iter()
                .enumerate()
                .map(|(c, cell)| CellSpot {
                    row: r,
                    rows,
                    cell: c,
                    cells: row.cells.len(),
                    first_row: r == 0,
                    last_row: to[r][c] + 1 == rows,
                    first_col: cols[r][c] == 0,
                    last_col: cols[r][c] + cell.span as usize >= grid,
                })
                .collect()
        })
        .collect()
}

/// What the style `style` and the switches `look` give every cell of
/// `table`, row by row.
pub fn resolve(
    styles: &dyn TableStyles,
    table: &Table,
    style: Option<&str>,
    look: TableLook,
) -> Vec<Vec<Styled>> {
    let margins = styles.table_margins(style, &table.props.own);
    spots(table)
        .iter()
        .map(|row| {
            row.iter()
                .map(|spot| styles.cell(style, look, spot, &table.props.own, margins))
                .collect()
        })
        .collect()
}

/// A cell's layer before and after: row, index in the row, the old layer and
/// the new one.
pub type LayerChange = (usize, usize, Option<Arc<CellLayer>>, Option<Arc<CellLayer>>);

/// What changed in a table when it was given another style or other
/// switches: its cells and, per cell, the layer its paragraphs had and have.
pub struct Refit {
    /// For each cell that has another layer: its row and index, and the
    /// layers it had and has.
    pub layers: Vec<LayerChange>,
    pub changed: bool,
}

/// Give `table` the style `style` and the switches `look`: the style and
/// the switches are set; the cells that had what the old ones gave them
/// have what the new ones give; the others keep what they have. The
/// paragraphs of the cells are not touched (see [`Refit::layers`]).
pub fn refit_table(
    styles: &dyn TableStyles,
    table: &mut Table,
    style: Option<Arc<str>>,
    look: TableLook,
) -> Refit {
    let old = resolve(
        styles,
        table,
        table.props.style.as_deref(),
        table.props.look,
    );
    let old_margins = styles.table_margins(table.props.style.as_deref(), &table.props.own);
    let new_margins = styles.table_margins(style.as_deref(), &table.props.own);
    let new = {
        // The cells' values for the new style, with the new table margins.
        spots(table)
            .iter()
            .map(|row| {
                row.iter()
                    .map(|spot| {
                        styles.cell(style.as_deref(), look, spot, &table.props.own, new_margins)
                    })
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
    };
    let mut out = Refit {
        layers: Vec::new(),
        changed: false,
    };
    if table.props.style != style || table.props.look != look {
        out.changed = true;
    }
    table.props.style = style;
    table.props.look = look;
    if table.props.cell_margins == old_margins && old_margins != new_margins {
        table.props.cell_margins = new_margins;
        out.changed = true;
    }
    for (r, row) in table.rows.iter_mut().enumerate() {
        for (c, cell) in row.cells.iter_mut().enumerate() {
            let (was, now) = (&old[r][c], &new[r][c]);
            // What the cell sets itself stays; so does what differs from the
            // old style's value (it was changed some other way).
            for i in 0..4 {
                if !cell.own.borders[i]
                    && cell.borders[i] == was.borders[i]
                    && was.borders[i] != now.borders[i]
                {
                    cell.borders[i] = now.borders[i];
                    out.changed = true;
                }
                if !cell.own.margins[i]
                    && cell.margins[i] == was.margins[i]
                    && was.margins[i] != now.margins[i]
                {
                    cell.margins[i] = now.margins[i];
                    out.changed = true;
                }
            }
            if !cell.own.shading && cell.shading == was.shading && was.shading != now.shading {
                cell.shading = now.shading;
                out.changed = true;
            }
            if cell.layer != now.layer {
                out.layers
                    .push((r, c, cell.layer.clone(), now.layer.clone()));
                cell.layer = now.layer.clone();
                out.changed = true;
            }
        }
    }
    out
}
