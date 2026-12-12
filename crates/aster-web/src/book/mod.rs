//! The state of one open workbook and every way it changes.
//!
//! [`Book`] holds the workbook the room serves (an `aster_sheets::Workbook`),
//! the stable id of each sheet, what saving must write (see
//! [`crate::marks`]) and each caller's undo and redo lists. It has no clock,
//! no randomness, no database and no tasks: [`Book::apply`] is the one piece
//! of code that turns a stored change into a new state, and it is the same
//! code for a change that has just arrived and for one read back from the
//! database when a room loads. Everything it needs to decide (the year a date
//! typed without one means, the time) comes in as arguments that are stored
//! with the change.
//!
//! The model crates do the real work (`set_cells`, `restyle`, `restructure`,
//! the sheet functions); this file follows how `aster-shell` calls them for
//! the same operations, including what it records for saving and what it
//! keeps for undo.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::Arc;

use aster_ooxml::{xlsx, xlsx_save};
use aster_sheets::edit::Change;
use aster_sheets::input::{self, Entry, Reading};
use aster_sheets::restyle::{LineFormat, StyleEdit, is_whole};
use aster_sheets::structure::{Inherited, Lines};
use aster_sheets::{
    Cell, CellRange, CellRef, Computed, DateOrder, Edit, Format, HAlign, MAX_COLUMNS, MAX_ROWS,
    NameProblem, Sheet, VAlign, Value, Workbook, column_name,
};
use serde::{Deserialize, Serialize};

use crate::error::{ApiError, ApiResult, reason};
use crate::marks::{SavePlan, SheetMarks};
use crate::protocol::{
    Align, Axis, ClearWhat, EntryType, Op, Patch, Range, SheetCells, StylePatch,
    VAlign as WireVAlign, WorkbookInfo,
};
use crate::view;

/// The most cells one change may touch.
pub const MAX_OP_CELLS: usize = 50_000;
/// The longest text of one cell (Excel's own limit).
const MAX_INPUT_CHARS: usize = 32_767;
/// The most lines one resize touches.
const MAX_RESIZED: u32 = 20_000;
/// When more cells than this changed, the client reads the sheet again.
const MAX_PATCH_CELLS: usize = 5_000;
/// How many insertions and deletions of lines a room remembers, to move
/// changes made against an older `seq`.
const MAX_STRUCTURAL: usize = 5_000;
/// How many steps of undo one caller has.
const MAX_UNDO: usize = 100;

/// A change as it is kept in the `ops` table. Everything a replay needs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Record {
    Op {
        op: Op,
    },
    Undo {
        target_seq: u64,
    },
    Redo {
        target_seq: u64,
    },
    /// The workbook was made equal to a saved version.
    Restore {
        version: String,
    },
}

/// What the room must tell the calculation thread after a change.
#[derive(Clone, Debug, PartialEq)]
pub enum Calc {
    Nothing,
    /// Cells changed: tell the engine.
    Edits(Vec<Edit>),
    /// Lines or sheets moved: the engine starts again from the workbook.
    Reload,
}

/// What a change did, for the room to tell everyone.
#[derive(Clone, Debug)]
pub struct Applied {
    pub seq: u64,
    pub op: crate::protocol::AppliedOp,
    pub patch: Patch,
    pub calc: Calc,
    pub note: Note,
}

/// The history entry of a change, as it is kept with it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    #[serde(rename = "type")]
    pub kind: EntryType,
    pub sheet_name: Option<String>,
    pub range: Option<String>,
    pub cells: u64,
    pub detail: Option<String>,
}

/// Who is changing the workbook.
#[derive(Clone, Copy, Debug)]
pub struct Who<'a> {
    pub id: &'a str,
    /// An AI token: formulas that could reach outside the workbook are
    /// refused.
    pub ai: bool,
}

/// The sheets, their names and ids, as one step left them or found them.
#[derive(Clone, Debug)]
struct Snapshot {
    sheets: Vec<Sheet>,
    names: Vec<aster_sheets::model::DefinedName>,
    ids: Vec<u32>,
}

/// What lines or sheets did, for what saving records and for undo.
#[derive(Clone, Debug)]
enum Structure {
    Lines {
        sheet: usize,
        lines: Lines,
        others: Vec<(usize, CellRef)>,
        inherited: Inherited,
        print_area: bool,
    },
    Added {
        index: usize,
    },
    Renamed {
        formulas: Vec<(usize, CellRef)>,
    },
    Deleted {
        index: usize,
        formulas: Vec<(usize, CellRef)>,
        marks: SheetMarks,
        origin: Option<usize>,
    },
}

/// The effect of one change, enough to take it back and put it back.
#[derive(Clone, Debug)]
enum Effect {
    /// Cells (and whole lines' formats) changed. `Change::sheet` holds the
    /// sheet's id, which stays when sheets come and go.
    Cells {
        changes: Vec<Change>,
        lines: Vec<(u32, LineFormat)>,
    },
    /// Sizes: sheet id, columns or rows, and each line's size before and
    /// after.
    Resize {
        sheet: u32,
        columns: bool,
        sizes: Vec<(u32, f64, f64)>,
    },
    Structure {
        kind: Structure,
        before: Box<Snapshot>,
        after: Box<Snapshot>,
    },
}

/// One step of a caller's undo or redo list.
#[derive(Clone, Debug)]
struct UndoStep {
    /// The `seq` of the change as it last happened (made, undone or redone).
    seq: u64,
    /// The seq of the change as it was made first.
    origin: u64,
    effect: Effect,
    note: Note,
}

/// Rows or columns inserted or deleted, or a sheet deleted, at a `seq`:
/// changes made against an older one are moved through these.
#[derive(Clone, Debug)]
struct Moved {
    seq: u64,
    sheet: u32,
    change: MovedBy,
}

#[derive(Clone, Copy, Debug)]
enum MovedBy {
    Lines(Lines),
    SheetDeleted,
}

/// An open workbook.
pub struct Book {
    wb: Workbook,
    ids: Vec<u32>,
    next_id: u32,
    plan: SavePlan,
    seq: u64,
    moved: VecDeque<Moved>,
    /// Changes at or before this `seq` can no longer be moved.
    moved_floor: u64,
    undo: HashMap<String, Vec<UndoStep>>,
    redo: HashMap<String, Vec<UndoStep>>,
}

fn name_problem(problem: &NameProblem) -> ApiError {
    match problem {
        NameProblem::Taken => ApiError::invalid_op(reason::NAME_TAKEN, "a sheet has that name"),
        NameProblem::Empty => ApiError::invalid_op(reason::BAD_SHEET_NAME, "the name is empty"),
        NameProblem::TooLong => ApiError::invalid_op(
            reason::BAD_SHEET_NAME,
            "the name is longer than 31 characters",
        ),
        NameProblem::Character(c) => ApiError::invalid_op(
            reason::BAD_SHEET_NAME,
            format!("a sheet name cannot have {c:?}"),
        ),
        NameProblem::Reserved => {
            ApiError::invalid_op(reason::BAD_SHEET_NAME, "that name is kept by Excel")
        }
    }
}

fn out_of_range(what: &str) -> ApiError {
    ApiError::invalid_op(reason::OUT_OF_RANGE, format!("{what} is outside the sheet"))
}

fn too_many() -> ApiError {
    ApiError::invalid_op(
        reason::TOO_MANY_CELLS,
        format!("a change may touch at most {MAX_OP_CELLS} cells"),
    )
}

/// The year of a time in milliseconds since 1970, for dates typed without
/// one.
fn year_of(at_ms: i64) -> i64 {
    let days = at_ms.div_euclid(86_400_000);
    aster_sheets::date_parts(days as f64 + 25_569.0, false).map_or(2026, |p| i64::from(p[0]))
}

/// A cell compared without the result a formula was last calculated to:
/// results arrive later and are not a change someone made.
fn same_cell(a: Option<&Cell>, b: Option<&Cell>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            a.style == b.style
                && a.formula == b.formula
                && (a.formula.is_some() || a.value == b.value)
        }
        _ => false,
    }
}

/// A sheet with the results of its formulas taken out, to compare sheets.
fn without_results(sheet: &Sheet) -> Sheet {
    let mut copy = sheet.clone();
    let formulas: Vec<(CellRef, Cell)> = sheet
        .cells_in(CellRange::new(
            CellRef::new(0, 0),
            CellRef::new(MAX_ROWS - 1, MAX_COLUMNS - 1),
        ))
        .filter(|(_, cell)| cell.formula.is_some())
        .map(|(at, cell)| {
            (
                at,
                Cell {
                    value: Value::Empty,
                    ..cell.clone()
                },
            )
        })
        .collect();
    if formulas.is_empty() {
        return copy;
    }
    for (at, cell) in formulas {
        copy.put(at, Some(cell));
    }
    copy.refresh();
    copy
}

/// Merge the changes of one cell into one: the first `before`, the last
/// `after`. Cells that end as they began are left out.
fn net(changes: Vec<Change>) -> Vec<Change> {
    let mut out: Vec<Change> = Vec::with_capacity(changes.len());
    let mut at: HashMap<(usize, CellRef), usize> = HashMap::new();
    for change in changes {
        match at.get(&(change.sheet, change.at)) {
            Some(&i) => out[i].after = change.after,
            None => {
                at.insert((change.sheet, change.at), out.len());
                out.push(change);
            }
        }
    }
    out.retain(|c| c.before != c.after);
    out
}

fn a1(range: CellRange) -> String {
    range.to_string()
}

fn lines_text(columns: bool, first: u32, count: u32) -> String {
    let last = first.saturating_add(count.saturating_sub(1));
    if columns {
        format!("{}:{}", column_name(first), column_name(last))
    } else {
        format!("{}:{}", first + 1, last + 1)
    }
}

fn op_sheet(op: &Op) -> Option<u32> {
    match op {
        Op::SetCells { sheet, .. }
        | Op::Clear { sheet, .. }
        | Op::Format { sheet, .. }
        | Op::Resize { sheet, .. }
        | Op::Insert { sheet, .. }
        | Op::Delete { sheet, .. }
        | Op::RenameSheet { sheet, .. }
        | Op::DeleteSheet { sheet } => Some(*sheet),
        Op::AddSheet { .. } => None,
    }
}

/// The engine's edits for cell changes (`sheet` of each is an index).
pub fn edits(changes: &[Change]) -> Vec<Edit> {
    changes
        .iter()
        .map(
            |change| match change.after.as_ref().and_then(|c| c.formula.clone()) {
                Some(formula) => Edit::Formula {
                    sheet: change.sheet,
                    at: change.at,
                    formula: formula.to_string(),
                },
                None => Edit::Value {
                    sheet: change.sheet,
                    at: change.at,
                    value: change
                        .after
                        .as_ref()
                        .map(|c| c.value.clone())
                        .unwrap_or_default(),
                },
            },
        )
        .collect()
}

/// What touched on the sheets, collected while a change is applied, to write
/// the patch from afterwards.
#[derive(Default)]
struct Touched {
    cells: Vec<(usize, CellRef)>,
    reload: BTreeSet<usize>,
    /// Sheets whose shape (name, size, order) may have changed.
    meta: bool,
}

impl Touched {
    fn from_changes(changes: &[Change]) -> Self {
        Self {
            cells: changes.iter().map(|c| (c.sheet, c.at)).collect(),
            ..Self::default()
        }
    }
}

impl Book {
    /// A workbook read from an .xlsx. `ids` are the sheet ids the workbook
    /// had before and the next id to give (see [`Book::sheet_ids`]); with
    /// `None` the sheets are numbered from 1.
    pub fn from_xlsx(
        bytes: Vec<u8>,
        ids: Option<(Vec<u32>, u32)>,
        seq: u64,
    ) -> Result<Self, String> {
        let source = Arc::new(bytes);
        let wb = xlsx::read(source.to_vec()).map_err(|e| e.to_string())?;
        Ok(Self::with(source, wb, ids, seq))
    }

    fn with(source: Arc<Vec<u8>>, wb: Workbook, ids: Option<(Vec<u32>, u32)>, seq: u64) -> Self {
        let count = wb.sheets.len();
        let (ids, next_id) = match ids {
            Some((ids, next)) if ids.len() == count => {
                let top = ids.iter().copied().max().unwrap_or(0);
                (ids, next.max(top + 1))
            }
            _ => ((1..=count as u32).collect(), count as u32 + 1),
        };
        let plan = SavePlan::new(source, &wb);
        Self {
            wb,
            ids,
            next_id,
            plan,
            seq,
            moved: VecDeque::new(),
            moved_floor: seq,
            undo: HashMap::new(),
            redo: HashMap::new(),
        }
    }

    pub fn seq(&self) -> u64 {
        self.seq
    }

    pub fn workbook(&self) -> &Workbook {
        &self.wb
    }

    /// The id of each sheet, in the workbook's order, and the next id to
    /// give: kept with every saved version so that ids stay stable.
    pub fn sheet_ids(&self) -> (&[u32], u32) {
        (&self.ids, self.next_id)
    }

    /// The .xlsx for the workbook as it is now.
    pub fn save(&self) -> Result<Vec<u8>, String> {
        xlsx_save::save(
            self.plan.source().to_vec(),
            &self.wb,
            &self.plan.changes(&self.wb),
        )
        .map_err(|e| e.to_string())
    }

    /// What `save` needs, to run it on another thread.
    pub fn save_job(&self) -> SaveJob {
        SaveJob {
            source: self.plan.source().clone(),
            workbook: self.wb.clone(),
            changes: self.plan.changes(&self.wb),
        }
    }

    /// The workbook made equal to a version: its sheets, its ids. The undo
    /// lists and the moves remembered are forgotten, as they refer to
    /// what was.
    pub fn restore(
        &mut self,
        bytes: Vec<u8>,
        ids: Option<(Vec<u32>, u32)>,
        seq: u64,
    ) -> Result<(), String> {
        let source = Arc::new(bytes);
        let wb = xlsx::read(source.to_vec()).map_err(|e| e.to_string())?;
        // Ids are never reused, not even by the restored version.
        let next = ids.as_ref().map_or(0, |(_, next)| *next).max(self.next_id);
        let ids = ids.map(|(ids, _)| (ids, next));
        *self = Self::with(source, wb, ids, seq);
        Ok(())
    }

    // --- Reading ---

    pub fn index_of(&self, id: u32) -> Option<usize> {
        self.ids.iter().position(|&i| i == id)
    }

    pub fn sheet_id(&self, index: usize) -> Option<u32> {
        self.ids.get(index).copied()
    }

    /// The sheet with `id`, if it is a worksheet.
    fn worksheet(&self, id: u32) -> ApiResult<usize> {
        let index = self
            .index_of(id)
            .ok_or_else(|| ApiError::not_found(format!("no sheet {id}")))?;
        if self.wb.sheets[index].kind != aster_sheets::SheetKind::Worksheet {
            return Err(ApiError::not_found(format!("sheet {id} has no cells")));
        }
        Ok(index)
    }

    /// The sheet shown with this name (compared as Excel does: case does
    /// not count).
    pub fn sheet_by_name(&self, name: &str) -> Option<(u32, usize)> {
        let lower = name.to_lowercase();
        self.wb
            .sheets
            .iter()
            .enumerate()
            .find(|(_, s)| view::is_shown(s) && s.name.to_lowercase() == lower)
            .map(|(i, _)| (self.ids[i], i))
    }

    pub fn sheets_meta(&self) -> Vec<crate::protocol::SheetMeta> {
        shown_sheets(&self.wb, &self.ids)
    }

    pub fn info(&self, id: &str, title: &str) -> WorkbookInfo {
        WorkbookInfo {
            id: id.to_owned(),
            title: title.to_owned(),
            seq: self.seq,
            sheets: self.sheets_meta(),
        }
    }

    /// The cells of a range, cut to what one call answers.
    pub fn cells(&self, sheet: u32, range: Range) -> ApiResult<crate::protocol::CellsResult> {
        let index = self.worksheet(sheet)?;
        let answered = view::answerable(range).ok_or_else(|| out_of_range("the range"))?;
        let (cells, styles) = view::cells_in(&self.wb, &self.wb.sheets[index], answered);
        Ok(crate::protocol::CellsResult {
            seq: self.seq,
            range: view::wire_range(answered),
            cells,
            styles,
        })
    }

    // --- Results of the calculation ---

    /// Write calculated results into the workbook. Returns what changed
    /// as a patch. `first` is the calculation made right after loading: it
    /// only brings the values up to date and is not a change to save.
    pub fn apply_results(&mut self, results: &[Computed], first: bool) -> Option<Patch> {
        let changed = self.wb.apply_results(results);
        if changed.is_empty() {
            return None;
        }
        if !first {
            self.plan.results_changed(&changed);
        }
        let touched = Touched {
            cells: changed,
            ..Touched::default()
        };
        Some(self.patch(&touched, true))
    }

    // --- Moving changes made against an older seq ---

    /// `op` made against `base_seq`, moved through the rows and columns
    /// inserted or deleted since, so that it points at what its author saw.
    pub fn resolve(&self, op: &Op, base_seq: u64) -> ApiResult<Op> {
        if base_seq > self.seq {
            return Err(ApiError::params("base_seq is ahead of the workbook"));
        }
        let Some(sheet) = op_sheet(op) else {
            return Ok(op.clone());
        };
        let mut op = op.clone();
        if base_seq == self.seq {
            return Ok(op);
        }
        if base_seq < self.moved_floor {
            return Err(ApiError::conflict(
                "the change was made against a version too old to move it",
            ));
        }
        for step in self
            .moved
            .iter()
            .filter(|m| m.seq > base_seq && m.sheet == sheet)
        {
            match step.change {
                MovedBy::SheetDeleted => {
                    return Err(ApiError::not_found("the sheet was deleted"));
                }
                MovedBy::Lines(lines) => op = move_op(op, &lines)?,
            }
        }
        Ok(op)
    }

    fn remember_moved(&mut self, sheet: u32, change: MovedBy) {
        self.moved.push_back(Moved {
            seq: self.seq,
            sheet,
            change,
        });
        while self.moved.len() > MAX_STRUCTURAL {
            if let Some(old) = self.moved.pop_front() {
                self.moved_floor = old.seq;
            }
        }
    }

    // --- Applying ---

    /// Make a stored change. `at` is its time in milliseconds. On success
    /// the workbook is changed and the change has the next `seq`; on
    /// failure the workbook is as it was.
    pub fn apply(
        &mut self,
        who: Who<'_>,
        at: i64,
        record: &Record,
        want_patch: bool,
    ) -> ApiResult<Applied> {
        match record {
            Record::Op { op } => self.apply_op(who, at, op, want_patch),
            Record::Undo { target_seq } => self.step(who, *target_seq, true, want_patch),
            Record::Redo { target_seq } => self.step(who, *target_seq, false, want_patch),
            Record::Restore { .. } => Err(ApiError::internal("a restore is not applied here")),
        }
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            sheets: self.wb.sheets.clone(),
            names: self.wb.names.clone(),
            ids: self.ids.clone(),
        }
    }

    fn put_snapshot(&mut self, snapshot: &Snapshot) {
        self.wb.sheets = snapshot.sheets.clone();
        self.wb.names = snapshot.names.clone();
        self.ids = snapshot.ids.clone();
    }

    fn matches(&self, snapshot: &Snapshot) -> bool {
        if self.ids != snapshot.ids || self.wb.names != snapshot.names {
            return false;
        }
        if self.wb.sheets == snapshot.sheets {
            return true;
        }
        self.wb.sheets.len() == snapshot.sheets.len()
            && self
                .wb
                .sheets
                .iter()
                .zip(&snapshot.sheets)
                .all(|(a, b)| a == b || without_results(a) == without_results(b))
    }

    fn apply_op(&mut self, who: Who<'_>, at: i64, op: &Op, want_patch: bool) -> ApiResult<Applied> {
        let styles_before = self.wb.styles.len();
        let extents = self.extents();
        let done = match op {
            Op::SetCells { sheet, cells } => self.set_cells(who, at, *sheet, cells),
            Op::Clear { sheet, range, what } => self.clear(*sheet, *range, *what),
            Op::Format {
                sheet,
                range,
                style,
            } => self.format(*sheet, *range, style),
            Op::Resize {
                sheet,
                axis,
                index,
                count,
                size,
            } => self.resize(*sheet, *axis, *index, *count, *size),
            Op::Insert {
                sheet,
                axis,
                index,
                count,
            } => self.lines(*sheet, *axis, *index, *count, true),
            Op::Delete {
                sheet,
                axis,
                index,
                count,
            } => self.lines(*sheet, *axis, *index, *count, false),
            Op::AddSheet { name } => self.add_sheet(name.as_deref()),
            Op::RenameSheet { sheet, name } => self.rename_sheet(*sheet, name),
            Op::DeleteSheet { sheet } => self.delete_sheet(*sheet),
        };
        let done = match done {
            Ok(mut done) => {
                // The sheets' shape changed too when cells went past the
                // edge of what they held.
                done.touched.meta |= extents != self.extents();
                done
            }
            Err(error) => {
                // A failed change leaves nothing behind, not even a style.
                self.wb.styles.truncate(styles_before);
                return Err(error);
            }
        };
        self.seq += 1;
        // Making a change starts the caller's redo list over.
        self.redo.remove(who.id);
        if let Some(effect) = done.effect {
            let stack = self.undo.entry(who.id.to_owned()).or_default();
            stack.push(UndoStep {
                seq: self.seq,
                origin: self.seq,
                effect,
                note: done.note.clone(),
            });
            if stack.len() > MAX_UNDO {
                stack.remove(0);
            }
        }
        if let Some((sheet, change)) = done.moved {
            self.remember_moved(sheet, change);
        }
        let patch = if want_patch {
            self.patch(&done.touched, false)
        } else {
            Patch::default()
        };
        Ok(Applied {
            seq: self.seq,
            op: crate::protocol::AppliedOp::Op(op.clone()),
            patch,
            calc: done.calc,
            note: done.note,
        })
    }

    /// How far each sheet's content reaches.
    fn extents(&self) -> Vec<(u32, u32)> {
        self.wb
            .sheets
            .iter()
            .map(|s| {
                s.used_range()
                    .map_or((0, 0), |u| (u.last.row + 1, u.last.col + 1))
            })
            .collect()
    }

    /// The reading of text typed into a cell: dates in the order of the
    /// cell's own date format, else year first.
    fn reading(&self, sheet: usize, at: CellRef, time: i64) -> Reading {
        let order = self
            .wb
            .sheets
            .get(sheet)
            .map(|s| self.wb.style(s.style_at(at)))
            .and_then(|style| style.format.date_order());
        Reading {
            order: order.unwrap_or(DateOrder::Ymd),
            date1904: self.wb.date1904,
            this_year: year_of(time),
        }
    }

    fn set_cells(
        &mut self,
        who: Who<'_>,
        time: i64,
        sheet: u32,
        inputs: &[crate::protocol::CellInput],
    ) -> ApiResult<Done> {
        let index = self.worksheet(sheet)?;
        if inputs.len() > MAX_OP_CELLS {
            return Err(too_many());
        }
        let mut puts = Vec::with_capacity(inputs.len());
        let mut formulas: Vec<(CellRef, String)> = Vec::new();
        let mut first: Option<CellRef> = None;
        let mut last: Option<CellRef> = None;
        for input in inputs {
            if input.r >= MAX_ROWS || input.c >= MAX_COLUMNS {
                return Err(out_of_range("a cell"));
            }
            if input.input.chars().count() > MAX_INPUT_CHARS {
                return Err(ApiError::invalid_op(
                    reason::OUT_OF_RANGE,
                    "a cell may hold at most 32,767 characters",
                ));
            }
            let at = CellRef::new(input.r, input.c);
            let reading = self.reading(index, at, time);
            let (entry, look) = input::read(&input.input, &reading);
            if who.ai
                && let Entry::Formula(formula) = &entry
                && let Some(why) = aster_sheets::formula::reaches_outside(formula)
            {
                return Err(ApiError::invalid_op(
                    reason::FORMULA_REACHES_OUTSIDE,
                    format!("the formula in {at} could reach outside the workbook: {why}"),
                ));
            }
            if let Entry::Formula(formula) = &entry {
                if let Some(why) = crate::formula_check::problem(formula) {
                    return Err(ApiError::invalid_op(
                        reason::BAD_FORMULA,
                        format!("{at}: {why}"),
                    ));
                }
                formulas.push((at, formula.clone()));
            }
            let cell = self.wb.entry_cell(index, at, entry, look);
            puts.push((at, cell));
            first = Some(first.map_or(at, |f| CellRef::new(f.row.min(at.row), f.col.min(at.col))));
            last = Some(last.map_or(at, |l| CellRef::new(l.row.max(at.row), l.col.max(at.col))));
        }
        let texts: Vec<(CellRef, &str)> =
            formulas.iter().map(|(at, f)| (*at, f.as_str())).collect();
        if let Some(bad) =
            crate::formula_check::first_unreadable(&self.wb.sheets[index].name, &texts)
        {
            return Err(ApiError::invalid_op(
                reason::BAD_FORMULA,
                format!("the formula in {} cannot be read", formulas[bad].0),
            ));
        }
        let changes = net(self.wb.set_cells(index, puts));
        self.plan.cells_changed(&changes);
        let range = first.zip(last).map(|(f, l)| a1(CellRange::new(f, l)));
        Ok(self.cells_done(
            changes,
            Vec::new(),
            Note {
                kind: EntryType::SetCells,
                sheet_name: Some(self.wb.sheets[index].name.clone()),
                range,
                cells: inputs.len() as u64,
                detail: None,
            },
        ))
    }

    /// The outcome of a change that put cells (and maybe lines' formats).
    fn cells_done(
        &mut self,
        changes: Vec<Change>,
        lines: Vec<(usize, LineFormat)>,
        note: Note,
    ) -> Done {
        let touched = Touched::from_changes(&changes);
        let calc = Calc::Edits(edits(&changes));
        // Whether anything was changed is judged without the results of
        // formulas, which come when they come: a replay, which has not
        // calculated yet, must reach the same answer as the live room.
        let changed = changes
            .iter()
            .any(|c| !same_cell(c.before.as_ref(), c.after.as_ref()));
        let effect = (changed || !lines.is_empty()).then(|| Effect::Cells {
            changes: changes
                .iter()
                .map(|c| Change {
                    sheet: self.ids[c.sheet] as usize,
                    ..c.clone()
                })
                .collect(),
            lines: lines
                .iter()
                .map(|(sheet, line)| (self.ids[*sheet], *line))
                .collect(),
        });
        Done {
            effect,
            touched,
            calc,
            note,
            moved: None,
        }
    }

    fn check_range(&self, range: Range) -> ApiResult<CellRange> {
        if range.r0 > range.r1
            || range.c0 > range.c1
            || range.r1 >= MAX_ROWS
            || range.c1 >= MAX_COLUMNS
        {
            return Err(out_of_range("the range"));
        }
        Ok(CellRange::new(
            CellRef::new(range.r0, range.c0),
            CellRef::new(range.r1, range.c1),
        ))
    }

    fn clear(&mut self, sheet: u32, range: Range, what: ClearWhat) -> ApiResult<Done> {
        let index = self.worksheet(sheet)?;
        let range = self.check_range(range)?;
        let whole = is_whole(&range);
        let area = u64::from(range.rows()) * u64::from(range.cols());
        if !whole && area > MAX_OP_CELLS as u64 && what != ClearWhat::Contents {
            return Err(too_many());
        }
        if matches!(what, ClearWhat::Contents | ClearWhat::All)
            && self.wb.sheets[index].cells_in(range).count() > MAX_OP_CELLS
        {
            return Err(too_many());
        }
        let mut changes: Vec<Change> = Vec::new();
        let mut lines: Vec<(usize, LineFormat)> = Vec::new();
        if matches!(what, ClearWhat::Formats | ClearWhat::All) {
            let (line_changes, cells) = if whole {
                self.wb.restyle_lines(index, range, &StyleEdit::Reset)
            } else {
                (Vec::new(), self.wb.restyle(index, range, &StyleEdit::Reset))
            };
            changes.extend(self.wb.set_cells(index, cells));
            for line in line_changes {
                self.plan.line_format(index, line.columns, line.line);
                lines.push((index, line));
            }
        }
        if matches!(what, ClearWhat::Contents | ClearWhat::All) {
            let cleared: Vec<(CellRef, Option<Cell>)> = self.wb.sheets[index]
                .cells_in(range)
                .filter(|(_, cell)| !cell.is_blank())
                .map(|(at, cell)| {
                    let kept = (cell.style != 0).then(|| Cell {
                        style: cell.style,
                        ..Cell::new(at.col, Value::Empty)
                    });
                    (at, kept)
                })
                .collect();
            changes.extend(self.wb.set_cells(index, cleared));
        }
        let changes = net(changes);
        self.plan.cells_changed(&changes);
        let note = Note {
            kind: EntryType::Clear,
            sheet_name: Some(self.wb.sheets[index].name.clone()),
            range: Some(a1(range)),
            cells: changes.len() as u64,
            detail: None,
        };
        Ok(self.cells_done(changes, lines, note))
    }

    fn format(&mut self, sheet: u32, range: Range, patch: &StylePatch) -> ApiResult<Done> {
        let index = self.worksheet(sheet)?;
        let range = self.check_range(range)?;
        let whole = is_whole(&range);
        let area = u64::from(range.rows()) * u64::from(range.cols());
        if !whole && area > MAX_OP_CELLS as u64 {
            return Err(too_many());
        }
        let edits = self.style_edits(patch)?;
        let mut changes: Vec<Change> = Vec::new();
        let mut lines: Vec<(usize, LineFormat)> = Vec::new();
        for edit in &edits {
            let cells = if whole {
                let (line_changes, cells) = self.wb.restyle_lines(index, range, edit);
                for line in line_changes {
                    self.plan.line_format(index, line.columns, line.line);
                    lines.push((index, line));
                }
                cells
            } else {
                self.wb.restyle(index, range, edit)
            };
            changes.extend(self.wb.set_cells(index, cells));
        }
        let changes = net(changes);
        self.plan.cells_changed(&changes);
        let note = Note {
            kind: EntryType::Format,
            sheet_name: Some(self.wb.sheets[index].name.clone()),
            range: Some(a1(range)),
            cells: changes.len() as u64,
            detail: None,
        };
        Ok(self.cells_done(changes, lines, note))
    }

    /// The edits a style patch means. Absent fields change nothing, `null`
    /// ones go back to what the workbook's first style has.
    fn style_edits(&self, patch: &StylePatch) -> ApiResult<Vec<StyleEdit>> {
        let base = self.wb.styles.first().cloned().unwrap_or_default();
        let bad = |message: String| ApiError::invalid_op(reason::BAD_STYLE, message);
        let mut edits = Vec::new();
        type Flag<'a> = (&'a Option<Option<bool>>, bool, fn(bool) -> StyleEdit);
        let flags: [Flag; 5] = [
            (&patch.bold, base.font.bold, StyleEdit::Bold),
            (&patch.italic, base.font.italic, StyleEdit::Italic),
            (&patch.underline, base.font.underline, StyleEdit::Underline),
            (&patch.strike, base.font.strike, StyleEdit::Strike),
            (&patch.wrap, base.wrap, StyleEdit::Wrap),
        ];
        for (value, default, make) in flags {
            if let Some(value) = value {
                edits.push(make(value.unwrap_or(default)));
            }
        }
        for (value, default, make) in [
            (
                &patch.color,
                base.font.color,
                StyleEdit::FontColor as fn(Option<aster_sheets::Rgba>) -> StyleEdit,
            ),
            (&patch.fill, base.fill, StyleEdit::Fill),
        ] {
            if let Some(value) = value {
                let colour = match value {
                    Some(text) => Some(
                        view::parse_hex(text)
                            .ok_or_else(|| bad(format!("{text:?} is not a colour like #1f9d8b")))?,
                    ),
                    None => default,
                };
                edits.push(make(colour));
            }
        }
        if let Some(align) = &patch.align {
            edits.push(StyleEdit::Align(align.map(|a| match a {
                Align::Left => HAlign::Left,
                Align::Center => HAlign::Center,
                Align::Right => HAlign::Right,
            })));
        }
        if let Some(valign) = &patch.valign {
            let valign = match valign {
                Some(WireVAlign::Top) => VAlign::Top,
                Some(WireVAlign::Middle) => VAlign::Center,
                Some(WireVAlign::Bottom) | None => VAlign::Bottom,
            };
            edits.push(StyleEdit::Patch(Box::new(aster_sheets::restyle::Patch {
                valign: Some(valign),
                ..Default::default()
            })));
        }
        if let Some(size) = &patch.font_size {
            let size = match size {
                Some(size) if size.is_finite() && (1.0..=409.0).contains(size) => *size as f32,
                Some(size) => {
                    return Err(bad(format!("a font size of {size} is not from 1 to 409")));
                }
                None => base.font.size,
            };
            edits.push(StyleEdit::Size(size));
        }
        if let Some(code) = &patch.number_format {
            let code = code.as_deref().unwrap_or("General");
            if code.chars().count() > 255 || code.chars().any(char::is_control) {
                return Err(bad("the number format is not a format code".to_owned()));
            }
            let code = if code.is_empty() { "General" } else { code };
            let id = aster_sheets::numfmt::builtin_id(code)
                .unwrap_or(aster_sheets::style::UNNUMBERED_FORMAT);
            let format = if id == aster_sheets::style::UNNUMBERED_FORMAT {
                Format::parse(code)
            } else {
                Format::builtin(id)
            };
            edits.push(StyleEdit::Format(id, Arc::new(format)));
        }
        Ok(edits)
    }

    fn resize(
        &mut self,
        sheet: u32,
        axis: Axis,
        first: u32,
        count: u32,
        size: f64,
    ) -> ApiResult<Done> {
        let index = self.worksheet(sheet)?;
        let columns = axis == Axis::Col;
        let limit = if columns { MAX_COLUMNS } else { MAX_ROWS };
        if count == 0 || count > MAX_RESIZED || first >= limit || first + count > limit {
            return Err(out_of_range("the lines"));
        }
        if !size.is_finite() || !(1.0..=5_000.0).contains(&size) {
            return Err(out_of_range("the size"));
        }
        let target = &mut self.wb.sheets[index];
        let line_axis = if columns {
            &mut target.columns
        } else {
            &mut target.row_sizes
        };
        let sizes: Vec<(u32, f64, f64)> = (first..first + count)
            .map(|line| (line, line_axis.size(line), size))
            .filter(|(_, before, after)| before != after)
            .collect();
        line_axis.set(first, first + count, size);
        for &(line, _, _) in &sizes {
            self.plan.resized(index, columns, line);
        }
        let note = Note {
            kind: EntryType::Resize,
            sheet_name: Some(self.wb.sheets[index].name.clone()),
            range: Some(lines_text(columns, first, count)),
            cells: 0,
            detail: None,
        };
        let effect = (!sizes.is_empty()).then_some(Effect::Resize {
            sheet,
            columns,
            sizes,
        });
        Ok(Done {
            effect,
            touched: Touched {
                meta: true,
                ..Touched::default()
            },
            calc: Calc::Nothing,
            note,
            moved: None,
        })
    }

    fn lines(
        &mut self,
        sheet: u32,
        axis: Axis,
        first: u32,
        count: u32,
        insert: bool,
    ) -> ApiResult<Done> {
        let index = self.worksheet(sheet)?;
        let columns = axis == Axis::Col;
        let limit = if columns { MAX_COLUMNS } else { MAX_ROWS };
        if count == 0 || first >= limit || first.checked_add(count).is_none_or(|end| end > limit) {
            return Err(out_of_range("the lines"));
        }
        let current = &self.wb.sheets[index];
        if let Some(holds) = &current.structure_blocker {
            return Err(ApiError::invalid_op(
                reason::STRUCTURE_BLOCKED,
                format!(
                    "the sheet holds something that cannot follow inserted or deleted lines ({holds})"
                ),
            ));
        }
        let lines = Lines {
            columns,
            at: first,
            count,
            insert,
        };
        if insert {
            let pushed_off = current.rows().iter().any(|row| {
                if columns {
                    row.cells
                        .iter()
                        .any(|c| c.col >= limit - count && !c.is_blank())
                } else {
                    row.index >= limit - count && row.cells.iter().any(|c| !c.is_blank())
                }
            });
            if pushed_off {
                return Err(out_of_range("the cells that would be pushed off the sheet"));
            }
        }
        let had_print_area = !current.print_area.is_empty();
        let before = self.snapshot();
        let others = self.wb.restructure(index, &lines);
        let inherited = self.wb.inherit_format(index, &lines);
        self.plan.lines_moved(index, lines, &others);
        self.plan.inherited(index, lines, &inherited);
        let print_area = had_print_area || !self.wb.sheets[index].print_area.is_empty();
        if print_area {
            self.plan.print_area_moved(index);
        }
        let after = self.snapshot();
        let mut touched = Touched {
            meta: true,
            ..Touched::default()
        };
        touched.reload.insert(index);
        touched.reload.extend(others.iter().map(|(s, _)| *s));
        let note = Note {
            kind: if insert {
                EntryType::Insert
            } else {
                EntryType::Delete
            },
            sheet_name: Some(self.wb.sheets[index].name.clone()),
            range: Some(lines_text(columns, first, count)),
            cells: 0,
            detail: None,
        };
        Ok(Done {
            effect: Some(Effect::Structure {
                kind: Structure::Lines {
                    sheet: index,
                    lines,
                    others,
                    inherited,
                    print_area,
                },
                before: Box::new(before),
                after: Box::new(after),
            }),
            touched,
            calc: Calc::Reload,
            note,
            moved: Some((sheet, MovedBy::Lines(lines))),
        })
    }

    fn add_sheet(&mut self, name: Option<&str>) -> ApiResult<Done> {
        let name = match name {
            Some(name) => {
                self.wb
                    .check_sheet_name(name, None)
                    .map_err(|p| name_problem(&p))?;
                name.to_owned()
            }
            None => self.wb.new_sheet_name("Sheet"),
        };
        let before = self.snapshot();
        let index = self.wb.add_sheet(&name);
        self.ids.push(self.next_id);
        self.next_id += 1;
        self.plan.sheet_added(index);
        let after = self.snapshot();
        let note = Note {
            kind: EntryType::AddSheet,
            sheet_name: Some(name.clone()),
            range: None,
            cells: 0,
            detail: Some(name),
        };
        Ok(Done {
            effect: Some(Effect::Structure {
                kind: Structure::Added { index },
                before: Box::new(before),
                after: Box::new(after),
            }),
            touched: Touched {
                meta: true,
                ..Touched::default()
            },
            calc: Calc::Reload,
            note,
            moved: None,
        })
    }

    fn rename_sheet(&mut self, sheet: u32, name: &str) -> ApiResult<Done> {
        let index = self.worksheet(sheet)?;
        self.wb
            .check_sheet_name(name, Some(index))
            .map_err(|p| name_problem(&p))?;
        let before = self.snapshot();
        let formulas = if self.wb.sheets[index].name == name {
            Vec::new()
        } else {
            self.wb.rename_sheet(index, name)
        };
        self.plan.formulas_rewritten(&formulas);
        let after = self.snapshot();
        let mut touched = Touched {
            meta: true,
            ..Touched::default()
        };
        touched.reload.extend(formulas.iter().map(|(s, _)| *s));
        let note = Note {
            kind: EntryType::RenameSheet,
            sheet_name: Some(name.to_owned()),
            range: None,
            cells: 0,
            detail: Some(name.to_owned()),
        };
        Ok(Done {
            effect: Some(Effect::Structure {
                kind: Structure::Renamed { formulas },
                before: Box::new(before),
                after: Box::new(after),
            }),
            touched,
            calc: Calc::Reload,
            note,
            moved: None,
        })
    }

    fn delete_sheet(&mut self, sheet: u32) -> ApiResult<Done> {
        let index = self.worksheet(sheet)?;
        let target = &self.wb.sheets[index];
        if let Some(holds) = &target.delete_blocker {
            return Err(ApiError::invalid_op(
                reason::SHEET_HELD,
                format!("the sheet holds something that deleting it would leave broken ({holds})"),
            ));
        }
        let others_shown = self
            .wb
            .sheets
            .iter()
            .enumerate()
            .filter(|(i, s)| *i != index && view::is_shown(s))
            .count();
        if others_shown == 0 {
            return Err(ApiError::invalid_op(
                reason::LAST_SHEET,
                "the last sheet cannot be deleted",
            ));
        }
        let name = target.name.clone();
        let before = self.snapshot();
        let (marks, origin) = self.plan.sheet_removed(index);
        let formulas = self.wb.delete_sheet(index);
        self.ids.remove(index);
        self.plan.formulas_rewritten(&formulas);
        let after = self.snapshot();
        let mut touched = Touched {
            meta: true,
            ..Touched::default()
        };
        touched.reload.extend(formulas.iter().map(|(s, _)| *s));
        let note = Note {
            kind: EntryType::DeleteSheet,
            sheet_name: Some(name),
            range: None,
            cells: 0,
            detail: None,
        };
        Ok(Done {
            effect: Some(Effect::Structure {
                kind: Structure::Deleted {
                    index,
                    formulas,
                    marks,
                    origin,
                },
                before: Box::new(before),
                after: Box::new(after),
            }),
            touched,
            calc: Calc::Reload,
            note,
            moved: Some((sheet, MovedBy::SheetDeleted)),
        })
    }

    // --- Undo and redo ---

    /// Undo (`back`) or redo the caller's latest change. `target` is the
    /// `seq` the caller named, or 0 to take whatever is next: a replay names
    /// it so that a stored change cannot take another one.
    fn step(
        &mut self,
        who: Who<'_>,
        target: u64,
        back: bool,
        want_patch: bool,
    ) -> ApiResult<Applied> {
        let nothing = if back {
            ApiError::invalid_op(reason::NOTHING_TO_UNDO, "there is nothing to undo")
        } else {
            ApiError::invalid_op(reason::NOTHING_TO_REDO, "there is nothing to redo")
        };
        let entry = {
            let lists = if back { &mut self.undo } else { &mut self.redo };
            let list = lists.get_mut(who.id).ok_or_else(|| nothing.clone())?;
            // A stored change names the step it took. Steps above it that
            // were lost to a conflict when it was made are lost now too.
            let at = if target == 0 {
                list.len().checked_sub(1)
            } else {
                list.iter().rposition(|step| step.origin == target)
            };
            let at = at.ok_or(nothing)?;
            list.truncate(at + 1);
            list.pop()
                .ok_or_else(|| ApiError::internal("an empty undo list"))?
        };
        let moved = self.run_effect(&entry, back)?;
        self.seq += 1;
        let applied_op = if back {
            crate::protocol::AppliedOp::Undo {
                target_seq: entry.origin,
            }
        } else {
            crate::protocol::AppliedOp::Redo {
                target_seq: entry.origin,
            }
        };
        let note = Note {
            kind: if back {
                EntryType::Undo
            } else {
                EntryType::Redo
            },
            ..entry.note.clone()
        };
        let other = if back { &mut self.redo } else { &mut self.undo };
        other.entry(who.id.to_owned()).or_default().push(UndoStep {
            seq: self.seq,
            ..entry
        });
        if let Some((sheet, change)) = moved.moved {
            self.remember_moved(sheet, change);
        }
        let patch = if want_patch {
            self.patch(&moved.touched, false)
        } else {
            Patch::default()
        };
        Ok(Applied {
            seq: self.seq,
            op: applied_op,
            patch,
            calc: moved.calc,
            note,
        })
    }

    /// The `seq` of the change an undo (or redo) of the caller would take,
    /// if there is one.
    pub fn next_step(&self, who: &str, back: bool) -> Option<u64> {
        let lists = if back { &self.undo } else { &self.redo };
        lists.get(who)?.last().map(|e| e.origin)
    }

    fn structure_moved_since(&self, sheet: u32, seq: u64) -> bool {
        self.moved.iter().any(|m| m.seq > seq && m.sheet == sheet)
    }

    /// Take an effect back (`back`) or put it again, if the workbook still
    /// is as the effect found (or left) it. Otherwise the answer is
    /// `conflict` and the step is gone from the list.
    fn run_effect(&mut self, entry: &UndoStep, back: bool) -> ApiResult<Done> {
        let conflict = || {
            ApiError::conflict(if back {
                "someone changed these cells since: the undo would overwrite their change"
            } else {
                "someone changed these cells since: the redo would overwrite their change"
            })
        };
        match &entry.effect {
            Effect::Cells { changes, lines } => {
                // What the cells must be now: what the change made (to take
                // it back), or what it found (to make it again).
                fn expect(c: &Change, back: bool) -> &Option<Cell> {
                    if back { &c.after } else { &c.before }
                }
                let mut indexed = Vec::with_capacity(changes.len());
                for change in changes {
                    let sheet = self.index_of(change.sheet as u32).ok_or_else(conflict)?;
                    if self.structure_moved_since(change.sheet as u32, entry.seq) {
                        return Err(conflict());
                    }
                    let now = self.wb.sheets[sheet].cell(change.at);
                    if !same_cell(now, expect(change, back).as_ref()) {
                        return Err(conflict());
                    }
                    indexed.push(Change {
                        sheet,
                        ..change.clone()
                    });
                }
                for (sheet, line) in lines {
                    let index = self.index_of(*sheet).ok_or_else(conflict)?;
                    let target = &self.wb.sheets[index];
                    let now = if line.columns {
                        target.column_style(line.line)
                    } else {
                        target.row_style(line.line)
                    };
                    if now != if back { line.after } else { line.before } {
                        return Err(conflict());
                    }
                }
                let applied: Vec<Change> = if back {
                    indexed.iter().rev().map(Change::inverse).collect()
                } else {
                    indexed
                };
                self.wb.apply(&applied);
                for (sheet, line) in lines {
                    if let Some(index) = self.index_of(*sheet) {
                        let style = if back { line.before } else { line.after };
                        self.wb
                            .set_line_style(index, line.columns, line.line, style);
                        self.plan.line_format(index, line.columns, line.line);
                    }
                }
                self.plan.cells_changed(&applied);
                let mut touched = Touched::from_changes(&applied);
                touched.meta = true;
                Ok(Done {
                    effect: None,
                    touched,
                    calc: Calc::Edits(edits(&applied)),
                    note: entry.note.clone(),
                    moved: None,
                })
            }
            Effect::Resize {
                sheet,
                columns,
                sizes,
            } => {
                let index = self.index_of(*sheet).ok_or_else(conflict)?;
                if self.structure_moved_since(*sheet, entry.seq) {
                    return Err(conflict());
                }
                let target = &mut self.wb.sheets[index];
                let axis = if *columns {
                    &mut target.columns
                } else {
                    &mut target.row_sizes
                };
                for &(line, before, after) in sizes {
                    let (now, to) = if back {
                        (after, before)
                    } else {
                        (before, after)
                    };
                    if axis.size(line) != now {
                        return Err(conflict());
                    }
                    axis.set(line, line + 1, to);
                    self.plan.resized(index, *columns, line);
                }
                Ok(Done {
                    effect: None,
                    touched: Touched {
                        meta: true,
                        ..Touched::default()
                    },
                    calc: Calc::Nothing,
                    note: entry.note.clone(),
                    moved: None,
                })
            }
            Effect::Structure {
                kind,
                before,
                after,
            } => {
                let (from, to) = if back {
                    (&**after, &**before)
                } else {
                    (&**before, &**after)
                };
                if !self.matches(from) {
                    return Err(conflict());
                }
                self.put_snapshot(to);
                let moved = self.structure_marks(kind, back);
                let mut touched = Touched {
                    meta: true,
                    ..Touched::default()
                };
                touched.reload.extend(0..self.wb.sheets.len());
                Ok(Done {
                    effect: None,
                    touched,
                    calc: Calc::Reload,
                    note: entry.note.clone(),
                    moved,
                })
            }
        }
    }

    /// What saving records when lines or sheets go back or come again, as
    /// the desktop application does for undo and redo of the same steps.
    fn structure_marks(&mut self, kind: &Structure, back: bool) -> Option<(u32, MovedBy)> {
        match kind {
            Structure::Lines {
                sheet,
                lines,
                others,
                inherited,
                print_area,
            } => {
                if back {
                    let inverse = Lines {
                        insert: !lines.insert,
                        ..*lines
                    };
                    self.plan.lines_moved(*sheet, inverse, others);
                    if *print_area {
                        self.plan.print_area_moved(*sheet);
                    }
                    if inverse.insert {
                        self.plan.restored(&self.wb, *sheet, *lines);
                    }
                } else {
                    self.plan.lines_moved(*sheet, *lines, others);
                    if *print_area {
                        self.plan.print_area_moved(*sheet);
                    }
                    self.plan.inherited(*sheet, *lines, inherited);
                    if lines.insert {
                        self.plan.restored(&self.wb, *sheet, *lines);
                    }
                }
                let id = self.ids.get(*sheet).copied()?;
                let now = if back {
                    Lines {
                        insert: !lines.insert,
                        ..*lines
                    }
                } else {
                    *lines
                };
                Some((id, MovedBy::Lines(now)))
            }
            Structure::Added { index } => {
                if back {
                    self.plan.sheet_removed(*index);
                } else {
                    self.plan.sheet_added(*index);
                }
                None
            }
            Structure::Renamed { formulas } => {
                self.plan.formulas_rewritten(formulas);
                None
            }
            Structure::Deleted {
                index,
                formulas,
                marks,
                origin,
            } => {
                if back {
                    self.plan.sheet_restored(*index, *origin, marks);
                    let moved_up: Vec<(usize, CellRef)> = formulas
                        .iter()
                        .map(|&(s, at)| (if s >= *index { s + 1 } else { s }, at))
                        .collect();
                    self.plan.formulas_rewritten(&moved_up);
                } else {
                    self.plan.sheet_removed(*index);
                    self.plan.formulas_rewritten(formulas);
                }
                None
            }
        }
    }

    // --- The patch ---

    /// What the cells and sheets touched look like now.
    fn patch(&self, touched: &Touched, only_cells: bool) -> Patch {
        let mut reload: BTreeSet<usize> = touched.reload.clone();
        let mut by_sheet: std::collections::BTreeMap<usize, Vec<CellRef>> = Default::default();
        for &(sheet, at) in &touched.cells {
            if !reload.contains(&sheet) {
                by_sheet.entry(sheet).or_default().push(at);
            }
        }
        let mut used = BTreeSet::new();
        let mut cells = Vec::new();
        for (sheet, mut places) in by_sheet {
            places.sort();
            places.dedup();
            let Some(target) = self.wb.sheets.get(sheet) else {
                continue;
            };
            if places.len() > MAX_PATCH_CELLS {
                reload.insert(sheet);
                continue;
            }
            let Some(id) = self.sheet_id(sheet) else {
                continue;
            };
            cells.push(SheetCells {
                sheet: id,
                cells: places
                    .into_iter()
                    .map(|at| view::view_at(&self.wb, target, at, &mut used))
                    .collect(),
            });
        }
        let reload_ids: Vec<u32> = reload.iter().filter_map(|&s| self.sheet_id(s)).collect();
        Patch {
            cells,
            styles: view::styles_of(&self.wb, &used),
            sheets: (touched.meta && !only_cells).then(|| self.sheets_meta()),
            reload: (!reload_ids.is_empty()).then_some(reload_ids),
        }
    }
}

/// The visible worksheets as the protocol lists them.
pub fn shown_sheets(wb: &Workbook, ids: &[u32]) -> Vec<crate::protocol::SheetMeta> {
    wb.sheets
        .iter()
        .zip(ids)
        .filter(|(sheet, _)| view::is_shown(sheet))
        .map(|(sheet, id)| view::sheet_meta(sheet, *id))
        .collect()
}

/// Everything needed to write an .xlsx, so that it can be done on another
/// thread while the room goes on.
pub struct SaveJob {
    source: Arc<Vec<u8>>,
    workbook: Workbook,
    changes: xlsx_save::Changes,
}

impl SaveJob {
    pub fn run(self) -> Result<Vec<u8>, String> {
        xlsx_save::save(self.source.to_vec(), &self.workbook, &self.changes)
            .map_err(|e| e.to_string())
    }
}

/// How a change came out.
struct Done {
    effect: Option<Effect>,
    touched: Touched,
    calc: Calc,
    note: Note,
    moved: Option<(u32, MovedBy)>,
}

/// A change moved through lines inserted or deleted after it was made.
fn move_op(op: Op, lines: &Lines) -> ApiResult<Op> {
    let conflict = || ApiError::conflict("the place the change pointed at was deleted");
    let along = |axis: Axis| (axis == Axis::Col) == lines.columns;
    let moved_range = |range: Range| -> ApiResult<Range> {
        let cells = CellRange::new(
            CellRef::new(range.r0, range.c0),
            CellRef::new(range.r1, range.c1),
        );
        lines
            .moved_range(cells)
            .map(view::wire_range)
            .ok_or_else(conflict)
    };
    Ok(match op {
        Op::SetCells { sheet, cells } => {
            let mut moved = Vec::with_capacity(cells.len());
            for mut cell in cells {
                if lines.columns {
                    cell.c = lines.moved(cell.c).ok_or_else(conflict)?;
                } else {
                    cell.r = lines.moved(cell.r).ok_or_else(conflict)?;
                }
                moved.push(cell);
            }
            Op::SetCells {
                sheet,
                cells: moved,
            }
        }
        Op::Clear { sheet, range, what } => Op::Clear {
            sheet,
            range: moved_range(range)?,
            what,
        },
        Op::Format {
            sheet,
            range,
            style,
        } => Op::Format {
            sheet,
            range: moved_range(range)?,
            style,
        },
        Op::Resize {
            sheet,
            axis,
            index,
            count,
            size,
        } if along(axis) => {
            let (first, last) = lines
                .moved_span(index, index.saturating_add(count.saturating_sub(1)))
                .ok_or_else(conflict)?;
            Op::Resize {
                sheet,
                axis,
                index: first,
                count: last - first + 1,
                size,
            }
        }
        Op::Insert {
            sheet,
            axis,
            index,
            count,
        } if along(axis) => Op::Insert {
            sheet,
            axis,
            // Where the line went; if it was deleted, where its place is now.
            index: lines.moved(index).unwrap_or(lines.at),
            count,
        },
        Op::Delete {
            sheet,
            axis,
            index,
            count,
        } if along(axis) => {
            let (first, last) = lines
                .moved_span(index, index.saturating_add(count.saturating_sub(1)))
                .ok_or_else(conflict)?;
            Op::Delete {
                sheet,
                axis,
                index: first,
                count: last - first + 1,
            }
        }
        other => other,
    })
}

/// A new workbook: one empty sheet.
pub fn blank() -> Vec<u8> {
    xlsx_save::blank("Sheet1", "Calibri")
}

#[cfg(test)]
mod fixture;
#[cfg(test)]
mod tests;
