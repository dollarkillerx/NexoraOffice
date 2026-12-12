//! What saving has to write: the record of changes since the workbook was
//! read from its .xlsx.
//!
//! The .xlsx writer (`aster_ooxml::xlsx_save::save`) rewrites only what a
//! [`Changes`] names and leaves every other byte of the file alone, which is
//! how charts, conditional formats, pictures and validation rules survive.
//! The desktop application fills a `Changes` as the person works
//! (`SheetTab` in `aster-shell`); this is the same bookkeeping, for the
//! changes this server makes, written the same way: a cell that changed is
//! marked, lines that moved are listed in order and every mark that sat on
//! them moves with them, and a sheet added or deleted shifts the marks of the
//! sheets after it.

use std::collections::BTreeSet;
use std::sync::Arc;

use aster_ooxml::xlsx_save::{Changes, DrawingSave, drawing_changes};
use aster_sheets::structure::{Inherited, Lines};
use aster_sheets::{CellRef, Change, Picture, Workbook, object};

/// What saving had to write on one sheet: kept when the sheet is deleted so
/// that undoing the deletion can put it back.
#[derive(Clone, Debug, Default)]
pub struct SheetMarks {
    dirty: Vec<CellRef>,
    edited: Vec<CellRef>,
    merges: bool,
    columns: Vec<u32>,
    rows: Vec<u32>,
    line_formats: Vec<(bool, u32)>,
    print_area: bool,
}

/// The pictures and charts each sheet of the file had, by its number in the
/// file, with their anchors moved by the lines inserted or deleted since.
/// Saving compares them with the pictures now to see what to write.
#[derive(Clone, Debug, Default)]
struct DrawingBase {
    base: std::collections::BTreeMap<usize, Vec<Picture>>,
}

impl DrawingBase {
    fn of(book: &Workbook) -> Self {
        Self {
            base: book
                .sheets
                .iter()
                .enumerate()
                .map(|(i, s)| (i, s.pictures.clone()))
                .collect(),
        }
    }

    fn moved(&mut self, file_sheet: usize, lines: &Lines) {
        if let Some(pictures) = self.base.get_mut(&file_sheet) {
            for picture in pictures {
                object::moved_by_lines(picture, lines);
            }
        }
    }

    fn drawings(
        &self,
        origins: &[Option<usize>],
        book: &Workbook,
    ) -> std::collections::BTreeMap<usize, DrawingSave> {
        let none = Vec::new();
        book.sheets
            .iter()
            .enumerate()
            .filter_map(|(i, sheet)| {
                let base = origins
                    .get(i)
                    .copied()
                    .flatten()
                    .and_then(|file| self.base.get(&file))
                    .unwrap_or(&none);
                drawing_changes(base, &sheet.pictures).map(|saved| (i, saved))
            })
            .collect()
    }
}

/// The record of changes since `source`, the file the workbook was read from.
#[derive(Clone, Debug)]
pub struct SavePlan {
    /// The .xlsx every mark is relative to.
    source: Arc<Vec<u8>>,
    dirty: BTreeSet<(usize, CellRef)>,
    edited: BTreeSet<(usize, CellRef)>,
    formulas_changed: bool,
    merges: BTreeSet<usize>,
    columns: BTreeSet<(usize, u32)>,
    rows: BTreeSet<(usize, u32)>,
    line_formats: BTreeSet<(usize, bool, u32)>,
    print_areas: BTreeSet<usize>,
    /// Lines inserted and deleted, in order, by the sheet's number in the
    /// file.
    structure: Vec<(usize, Lines)>,
    /// Each sheet's number in the file; `None` for one added since.
    origins: Vec<Option<usize>>,
    objects: DrawingBase,
}

impl SavePlan {
    /// A record for a workbook just read from `source`.
    pub fn new(source: Arc<Vec<u8>>, book: &Workbook) -> Self {
        Self {
            source,
            dirty: BTreeSet::new(),
            edited: BTreeSet::new(),
            formulas_changed: false,
            merges: BTreeSet::new(),
            columns: BTreeSet::new(),
            rows: BTreeSet::new(),
            line_formats: BTreeSet::new(),
            print_areas: BTreeSet::new(),
            structure: Vec::new(),
            origins: (0..book.sheets.len()).map(Some).collect(),
            objects: DrawingBase::of(book),
        }
    }

    /// The .xlsx `changes` are relative to.
    pub fn source(&self) -> &Arc<Vec<u8>> {
        &self.source
    }

    /// What to hand to the .xlsx writer for the workbook as it is now.
    pub fn changes(&self, book: &Workbook) -> Changes {
        Changes {
            cells: self.dirty.clone(),
            edited: self.edited.clone(),
            formulas_changed: self.formulas_changed,
            merges: self.merges.clone(),
            columns: self.columns.clone(),
            rows: self.rows.clone(),
            line_styles: self.line_formats.clone(),
            print_areas: self.print_areas.clone(),
            structure: self.structure.clone(),
            origins: self.origins.clone(),
            drawings: self.objects.drawings(&self.origins, book),
            ..Changes::default()
        }
    }

    /// Cells were typed, cleared, formatted or put back.
    pub fn cells_changed(&mut self, changes: &[Change]) {
        for change in changes {
            self.dirty.insert((change.sheet, change.at));
            self.edited.insert((change.sheet, change.at));
            self.formulas_changed |= change.touches_formula();
        }
    }

    /// Cells whose formulas were rewritten (a sheet renamed or deleted, a
    /// reference moved).
    pub fn formulas_rewritten(&mut self, cells: &[(usize, CellRef)]) {
        self.formulas_changed = true;
        self.dirty.extend(cells.iter().copied());
        self.edited.extend(cells.iter().copied());
    }

    /// Cells whose calculated result changed: written, but their formulas
    /// are left as the file has them.
    pub fn results_changed(&mut self, cells: &[(usize, CellRef)]) {
        self.dirty.extend(cells.iter().copied());
    }

    /// A column or row was resized.
    pub fn resized(&mut self, sheet: usize, columns: bool, line: u32) {
        if columns {
            self.columns.insert((sheet, line));
        } else {
            self.rows.insert((sheet, line));
        }
    }

    /// A whole row's or column's own format changed.
    pub fn line_format(&mut self, sheet: usize, columns: bool, line: u32) {
        self.line_formats.insert((sheet, columns, line));
    }

    /// Lines of `sheet` moved (inserted or deleted, or the move undone):
    /// what is marked for saving moves with them. `others` are the cells of
    /// other sheets whose formulas changed with the move.
    pub fn lines_moved(&mut self, sheet: usize, lines: Lines, others: &[(usize, CellRef)]) {
        let shift = |at: CellRef| -> Option<CellRef> {
            if lines.columns {
                Some(CellRef::new(at.row, lines.moved(at.col)?))
            } else {
                Some(CellRef::new(lines.moved(at.row)?, at.col))
            }
        };
        let remap = |set: &mut BTreeSet<(usize, CellRef)>| {
            *set = std::mem::take(set)
                .into_iter()
                .filter_map(|(s, at)| {
                    if s == sheet {
                        Some((s, shift(at)?))
                    } else {
                        Some((s, at))
                    }
                })
                .collect();
        };
        remap(&mut self.dirty);
        remap(&mut self.edited);
        let resized = if lines.columns {
            &mut self.columns
        } else {
            &mut self.rows
        };
        *resized = std::mem::take(resized)
            .into_iter()
            .filter_map(|(s, i)| {
                if s == sheet {
                    Some((s, lines.moved(i)?))
                } else {
                    Some((s, i))
                }
            })
            .collect();
        self.line_formats = std::mem::take(&mut self.line_formats)
            .into_iter()
            .filter_map(|(s, columns, i)| {
                if s == sheet && columns == lines.columns {
                    Some((s, columns, lines.moved(i)?))
                } else {
                    Some((s, columns, i))
                }
            })
            .collect();
        for &cell in others {
            self.dirty.insert(cell);
            self.edited.insert(cell);
        }
        self.formulas_changed = true;
        self.merges.insert(sheet);
        if let Some(Some(file)) = self.origins.get(sheet) {
            self.objects.moved(*file, &lines);
            // Undoing the last move takes it out rather than adding its
            // opposite: the file's rows keep their bytes (styles, hidden,
            // heights) and pictures their anchors.
            let undone = (
                *file,
                Lines {
                    insert: !lines.insert,
                    ..lines
                },
            );
            if self.structure.last() == Some(&undone) {
                self.structure.pop();
            } else {
                self.structure.push((*file, lines));
            }
        }
    }

    /// Cells and sizes that inserted lines took from their neighbour.
    pub fn inherited(&mut self, sheet: usize, lines: Lines, inherited: &Inherited) {
        self.dirty
            .extend(inherited.cells.iter().map(|&at| (sheet, at)));
        self.edited
            .extend(inherited.cells.iter().map(|&at| (sheet, at)));
        if inherited.line_style.is_some() {
            self.line_formats
                .extend((lines.at..lines.at + lines.count).map(|i| (sheet, lines.columns, i)));
        }
        if inherited.sized {
            let resized = if lines.columns {
                &mut self.columns
            } else {
                &mut self.rows
            };
            resized.extend((lines.at..lines.at + lines.count).map(|i| (sheet, i)));
        }
    }

    /// Deleted lines came back (undo of a delete): their cells and sizes
    /// are written again, the file lost them.
    pub fn restored(&mut self, book: &Workbook, sheet: usize, lines: Lines) {
        let Some(target) = book.sheets.get(sheet) else {
            return;
        };
        let span = lines.at..lines.at + lines.count;
        let mut cells = Vec::new();
        for row in target.rows() {
            for cell in &row.cells {
                let line = if lines.columns { cell.col } else { row.index };
                if span.contains(&line) {
                    cells.push((sheet, CellRef::new(row.index, cell.col)));
                }
            }
        }
        let axis = if lines.columns {
            &target.columns
        } else {
            &target.row_sizes
        };
        let custom: Vec<u32> = span
            .clone()
            .filter(|&i| axis.size(i) != axis.default_size())
            .collect();
        self.dirty.extend(cells.iter().copied());
        self.edited.extend(cells);
        let resized = if lines.columns {
            &mut self.columns
        } else {
            &mut self.rows
        };
        resized.extend(custom.into_iter().map(|i| (sheet, i)));
    }

    /// A print area, before or after the move, is for saving to write.
    pub fn print_area_moved(&mut self, sheet: usize) {
        self.print_areas.insert(sheet);
    }

    /// A sheet was added at `index`.
    pub fn sheet_added(&mut self, index: usize) {
        self.origins.insert(index, None);
        self.shift(index, true);
        self.formulas_changed = true;
    }

    /// The sheet at `index` was deleted (or its addition undone). Returns
    /// what saving had to write on it and which sheet of the file it was.
    pub fn sheet_removed(&mut self, index: usize) -> (SheetMarks, Option<usize>) {
        let marks = self.take_marks(index);
        let origin = if index < self.origins.len() {
            self.origins.remove(index)
        } else {
            None
        };
        self.shift(index, false);
        self.formulas_changed = true;
        (marks, origin)
    }

    /// A deleted sheet came back (undo): it is the file's again, with what
    /// had to be written on it.
    pub fn sheet_restored(&mut self, index: usize, origin: Option<usize>, marks: &SheetMarks) {
        self.shift(index, true);
        let at = index.min(self.origins.len());
        self.origins.insert(at, origin);
        if origin.is_some() {
            self.put_marks(index, marks);
        }
        self.formulas_changed = true;
    }

    /// The sheets from `index` on move up (a sheet came in there) or down
    /// (the sheet there went; take its marks first).
    fn shift(&mut self, index: usize, inserted: bool) {
        let shift = |s: usize| -> usize {
            if s < index {
                s
            } else if inserted {
                s + 1
            } else {
                s.saturating_sub(1)
            }
        };
        let cells = |set: &mut BTreeSet<(usize, CellRef)>| {
            *set = std::mem::take(set)
                .into_iter()
                .map(|(s, at)| (shift(s), at))
                .collect();
        };
        cells(&mut self.dirty);
        cells(&mut self.edited);
        let lines = |set: &mut BTreeSet<(usize, u32)>| {
            *set = std::mem::take(set)
                .into_iter()
                .map(|(s, i)| (shift(s), i))
                .collect();
        };
        lines(&mut self.columns);
        lines(&mut self.rows);
        self.line_formats = std::mem::take(&mut self.line_formats)
            .into_iter()
            .map(|(s, columns, i)| (shift(s), columns, i))
            .collect();
        for set in [&mut self.merges, &mut self.print_areas] {
            *set = std::mem::take(set).into_iter().map(shift).collect();
        }
    }

    fn take_marks(&mut self, index: usize) -> SheetMarks {
        let mut marks = SheetMarks::default();
        let cells = |set: &mut BTreeSet<(usize, CellRef)>| -> Vec<CellRef> {
            let taken: Vec<CellRef> = set
                .iter()
                .filter(|(s, _)| *s == index)
                .map(|&(_, at)| at)
                .collect();
            set.retain(|(s, _)| *s != index);
            taken
        };
        marks.dirty = cells(&mut self.dirty);
        marks.edited = cells(&mut self.edited);
        let lines = |set: &mut BTreeSet<(usize, u32)>| -> Vec<u32> {
            let taken: Vec<u32> = set
                .iter()
                .filter(|(s, _)| *s == index)
                .map(|&(_, i)| i)
                .collect();
            set.retain(|(s, _)| *s != index);
            taken
        };
        marks.columns = lines(&mut self.columns);
        marks.rows = lines(&mut self.rows);
        marks.merges = self.merges.remove(&index);
        marks.print_area = self.print_areas.remove(&index);
        marks.line_formats = self
            .line_formats
            .iter()
            .filter(|(s, _, _)| *s == index)
            .map(|&(_, columns, i)| (columns, i))
            .collect();
        self.line_formats.retain(|(s, _, _)| *s != index);
        marks
    }

    fn put_marks(&mut self, index: usize, marks: &SheetMarks) {
        self.dirty.extend(marks.dirty.iter().map(|&at| (index, at)));
        self.edited
            .extend(marks.edited.iter().map(|&at| (index, at)));
        self.columns
            .extend(marks.columns.iter().map(|&i| (index, i)));
        self.rows.extend(marks.rows.iter().map(|&i| (index, i)));
        if marks.merges {
            self.merges.insert(index);
        }
        if marks.print_area {
            self.print_areas.insert(index);
        }
        self.line_formats.extend(
            marks
                .line_formats
                .iter()
                .map(|&(columns, i)| (index, columns, i)),
        );
    }
}
