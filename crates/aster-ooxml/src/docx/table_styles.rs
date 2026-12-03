//! What the table styles of a file give a cell, for the model: the other
//! half of [`aster_writer::table_style`], asked when a table gets another
//! style or other look switches. It does what the reader does for each cell
//! of a table it reads, without the cell's own `tcPr`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use aster_writer::table_style::{CellSpot, Styled, TableLook, TableOwn, TableStyles};
use aster_writer::{CellLayer, StyleKind, Twips};

use super::props::{ParaPartial, RunProps, finalize_para, finalize_run, merge_sides};
use super::styles::{Cond, CondFormat, Styles, TableStyleRaw, final_sides};
use super::table::TblBorders;

/// The formats of a cell and the layer its paragraphs get.
type Formats = Arc<(CondFormat, Arc<CellLayer>)>;

/// The table styles of a file.
pub struct TableResolver {
    /// Every table style: its id and the styles it is based on, root first
    /// (the style itself last).
    styles: Vec<Entry>,
    default: Option<usize>,
    defaults_run: RunProps,
    defaults_para: ParaPartial,
    cache: Mutex<HashMap<(usize, u16), Formats>>,
}

struct Entry {
    id: Arc<str>,
    chain: Vec<Arc<TableStyleRaw>>,
}

impl std::fmt::Debug for TableResolver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "TableResolver({} styles)", self.styles.len())
    }
}

impl Styles {
    /// What the table styles give cells, for the model.
    pub fn table_resolver(&self) -> TableResolver {
        let mut styles = Vec::new();
        let mut default = None;
        for (i, raw) in self.raw.iter().enumerate() {
            if raw.kind != StyleKind::Table {
                continue;
            }
            if raw.default && default.is_none() {
                default = Some(styles.len());
            }
            let chain = self
                .chain_indexes(i)
                .into_iter()
                .filter_map(|at| self.raw[at].table.clone().map(Arc::new))
                .collect();
            styles.push(Entry {
                id: raw.id.clone(),
                chain,
            });
        }
        TableResolver {
            styles,
            default,
            defaults_run: self.defaults_run.clone(),
            defaults_para: self.defaults_para.clone(),
            cache: Mutex::new(HashMap::new()),
        }
    }
}

impl TableResolver {
    /// The style a table with this name has: the named table style, else
    /// the default one.
    fn index(&self, style: Option<&str>) -> Option<usize> {
        style
            .and_then(|id| self.styles.iter().position(|s| &*s.id == id))
            .or(self.default)
    }

    /// The formats of a cell with the conditions in `mask`, and the layer
    /// its paragraphs get.
    fn format(&self, style: usize, mask: u16) -> Formats {
        if let Some(found) = self
            .cache
            .lock()
            .ok()
            .and_then(|c| c.get(&(style, mask)).cloned())
        {
            return found;
        }
        let mut format = CondFormat::default();
        for table in &self.styles[style].chain {
            format.merge(&table.whole);
            for cond in Cond::ALL {
                if mask & cond.bit() == 0 {
                    continue;
                }
                for (c, f) in &table.conds {
                    if *c == cond {
                        format.merge(f);
                    }
                }
            }
        }
        let run = finalize_run(&[&self.defaults_run, &format.run]);
        let mut lower = self.defaults_para.clone();
        lower.merge(&format.para);
        let layer = Arc::new(CellLayer {
            para: finalize_para(&lower, run.size, 240),
            run,
        });
        let made = Arc::new((format, layer));
        if let Ok(mut cache) = self.cache.lock() {
            cache.insert((style, mask), made.clone());
        }
        made
    }
}

impl TableStyles for TableResolver {
    fn default_style(&self) -> Option<Arc<str>> {
        self.default.map(|i| self.styles[i].id.clone())
    }

    fn table_margins(&self, style: Option<&str>, own: &TableOwn) -> [Twips; 4] {
        let whole = self.index(style).map(|s| self.format(s, 0));
        let mut margins = aster_writer::TableProps::default().cell_margins;
        if let Some(whole) = &whole {
            for (m, s) in margins.iter_mut().zip(&whole.0.margins) {
                if let Some(s) = s {
                    *m = *s;
                }
            }
        }
        for (m, s) in margins.iter_mut().zip(&own.margins) {
            if let Some(s) = s {
                *m = *s;
            }
        }
        margins
    }

    fn cell(
        &self,
        style: Option<&str>,
        look: TableLook,
        spot: &CellSpot,
        own: &TableOwn,
        table_margins: [Twips; 4],
    ) -> Styled {
        let found = self.index(style).map(|s| {
            let mask = cond_mask(&look, spot.row, spot.rows, spot.cell, spot.cells);
            self.format(s, mask)
        });
        let cf = found.as_deref().map(|f| &f.0);
        let mut layers = [None; 4];
        if let Some(cf) = cf {
            merge_sides(
                &mut layers,
                &cf.borders
                    .for_cell(spot.first_row, spot.last_row, spot.first_col, spot.last_col),
            );
            merge_sides(&mut layers, &cf.cell_borders);
        }
        merge_sides(&mut layers, &own.borders.for_cell(spot));
        let mut margins = table_margins;
        if let Some(cf) = cf {
            for i in 0..4 {
                if let (Some(s), None) = (cf.margins[i], own.margins[i]) {
                    margins[i] = s;
                }
            }
        }
        Styled {
            borders: final_sides(&layers),
            shading: cf.and_then(|f| f.shading).flatten(),
            margins,
            layer: found.as_ref().map(|f| f.1.clone()),
        }
    }
}

/// Which conditional formats a cell has: the bits of [`Cond`].
pub fn cond_mask(look: &TableLook, row: usize, rows: usize, cell: usize, cells: usize) -> u16 {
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

impl TblBorders {
    /// The table's own borders as the model keeps them.
    pub fn to_own(&self) -> aster_writer::table_style::OwnBorders {
        aster_writer::table_style::OwnBorders {
            sides: self.sides,
            inside_h: self.inside_h,
            inside_v: self.inside_v,
        }
    }
}
