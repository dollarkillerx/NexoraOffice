//! What the Format Cells dialog, the number buttons, Clear, the size
//! commands (column width, row height, autofit) and the status bar's
//! statistics do to a workbook. Each is one function on the tab and one undo
//! step; `sheet_cells_ui.rs` puts them on the screen.
//!
//! A child of `office`, because the history's steps are private to it.

use std::collections::BTreeSet;
use std::sync::Arc;

use aster_sheets::numfmt::{self, Lang};
use aster_sheets::restyle::{Patch, StyleEdit, is_whole};
use aster_sheets::style::UNNUMBERED_FORMAT;
use aster_sheets::{CellRange, CellRef, Format, MAX_COLUMNS, MAX_ROWS};
use aster_surface::sheet_view::{MIN_SIZE, Resize};

use super::{Change, CommentStep, SheetTab, Step};
use crate::sheet_cells_form::{CellsForm, MergeChange, Opening, Sample, merge_state};
use crate::toolbar::Command;

/// What "clear" takes away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClearKind {
    All,
    Formats,
    Contents,
    Comments,
}

/// What a width or height question is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SizeKind {
    ColumnWidth,
    RowHeight,
    /// The width of the columns that have none of their own.
    DefaultWidth,
}

/// A size command that could not be done as asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SizeRefusal {
    /// More rows or columns than one step takes.
    TooMany,
}

/// The most rows or columns one size command changes.
pub const MAX_LINES: u32 = 20_000;

/// The numbers the status bar shows for a selection, already worded as the
/// active cell's format shows them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatsLine {
    pub average: String,
    pub count: String,
    pub sum: String,
}

/// The pixels between a column's width in characters and its width on the
/// screen (Excel adds five for the grid line and padding).
const COLUMN_PADDING: f64 = 5.0;

/// The smallest and largest column width in characters, and row height in
/// points, the dialogs take.
pub const MAX_COLUMN_CHARS: f64 = 255.0;
pub const MAX_ROW_POINTS: f64 = 409.5;

impl Step {
    /// Take what `other` did as part of this step.
    fn absorb(&mut self, other: Step) {
        self.changes.extend(other.changes);
        self.merges.extend(other.merges);
        self.sizes.extend(other.sizes);
        self.frozen.extend(other.frozen);
        self.comments.extend(other.comments);
        self.line_formats.extend(other.line_formats);
        self.print_areas.extend(other.print_areas);
        self.data.extend(other.data);
        self.pictures.extend(other.pictures);
        // The filter of the sheet: from how it was first to how it ended.
        match (&mut self.filter, other.filter) {
            (None, filter) => self.filter = filter,
            (Some(mine), Some(theirs)) if mine.0 == theirs.0 => mine.2 = theirs.2,
            _ => {}
        }
        // A step that did not note how many styles there were (a chart, a
        // rule) leaves it to the one that did.
        if self.styles_before == 0 {
            self.styles_before = other.styles_before;
        }
        // A call changes the structure of one sheet at most once.
        if self.lines.is_none() {
            self.lines = other.lines;
        }
        if self.sheets.is_none() {
            self.sheets = other.sheets;
        }
        if self.extra.is_none() {
            self.extra = other.extra;
        }
    }
}

impl SheetTab {
    /// Make the steps pushed since the history was `depth` deep one.
    pub(crate) fn join_steps(&mut self, depth: usize) {
        if self.history.undo.len() <= depth + 1 {
            return;
        }
        // In the order they were done: redo applies them in that order.
        let later: Vec<Step> = self.history.undo.drain(depth + 1..).collect();
        if let Some(first) = self.history.undo.get_mut(depth) {
            for step in later {
                first.absorb(step);
            }
        }
    }

    // --- Format Cells -------------------------------------------------------

    /// The dialog for the selection, filled in from its cells.
    pub fn cells_form(&self, language: &str) -> Option<CellsForm> {
        let sheet = self.view.sheet()?;
        let workbook = self.view.workbook();
        let range = self.view.selection();
        let active = self.view.selected();
        let active = sheet.merge_at(active).map_or(active, |m| m.first);
        let mut indices: Vec<u32> = vec![sheet.style_at(active)];
        let mut seen: BTreeSet<u32> = indices.iter().copied().collect();
        let mut stored = 0u64;
        for (_, cell) in sheet.cells_in(range).take(200_000) {
            stored += 1;
            if seen.insert(cell.style) {
                indices.push(cell.style);
            }
        }
        // Cells that hold nothing have the sheet's plain style.
        if stored < u64::from(range.rows()) * u64::from(range.cols()) && seen.insert(0) {
            indices.push(0);
        }
        let styles: Vec<aster_sheets::CellStyle> =
            indices.iter().map(|i| workbook.style(*i)).collect();
        let sample = match sheet.cell(active).map(|c| &c.value) {
            Some(aster_sheets::Value::Number(n)) => Sample::Number(*n),
            Some(aster_sheets::Value::Text(t)) => Sample::Text(t.to_string()),
            _ => Sample::None,
        };
        let mut codes: Vec<String> = Vec::new();
        for style in workbook.styles.iter().take(2_000) {
            let code = style.format.code();
            if code != "General" && !code.is_empty() && !codes.iter().any(|c| c == code) {
                codes.push(code.to_owned());
            }
        }
        Some(CellsForm::open(Opening {
            lang: Lang::of(language),
            styles: &styles,
            sample,
            date1904: workbook.date1904,
            workbook_codes: codes,
            merge: merge_state(
                sheet.merges.contains(&range),
                sheet.merges.iter().any(|m| m.intersects(&range)),
            ),
            merge_possible: range.first != range.last && !is_whole(&range),
        }))
    }

    /// Apply what the dialog changed to the selection: one undo step, the
    /// merge included.
    pub fn apply_cells_form(&mut self, patch: &Patch, merge: MergeChange) -> Vec<Change> {
        self.view.cancel_edit();
        let depth = self.history.undo.len();
        let mut changes = Vec::new();
        if !patch.is_empty() {
            changes.extend(self.format(&StyleEdit::Patch(Box::new(patch.clone()))));
        }
        if merge != MergeChange::Keep {
            changes.extend(self.merge_with(false));
        }
        self.join_steps(depth);
        changes
    }

    // --- Clear ----------------------------------------------------------------

    /// Take away what `kind` says from the selected cells: one undo step.
    /// Returns the cells that changed; a note taken away changes none, so
    /// whether anything happened is also `history.version()`.
    pub fn clear(&mut self, kind: ClearKind) -> Vec<Change> {
        self.view.cancel_edit();
        let depth = self.history.undo.len();
        let sheet = self.view.sheet_index();
        let range = self.view.selection();
        let mut changes = Vec::new();
        match kind {
            ClearKind::Contents => changes = self.clear_selection(),
            ClearKind::Formats => {
                changes = self.format(&StyleEdit::Reset);
                self.unmerge_in(sheet, range);
            }
            ClearKind::All => {
                changes = self.format(&StyleEdit::Reset);
                let stored: Vec<(CellRef, Option<aster_sheets::Cell>)> = self
                    .view
                    .sheet()
                    .map(|s| s.cells_in(range).map(|(at, _)| (at, None)).collect())
                    .unwrap_or_default();
                if !stored.is_empty() {
                    changes.extend(self.put(stored));
                }
                self.unmerge_in(sheet, range);
                self.clear_comments_in(sheet, range);
            }
            ClearKind::Comments => self.clear_comments_in(sheet, range),
        }
        self.join_steps(depth);
        changes
    }

    /// Split the merged areas the range touches. One step of its own.
    pub(crate) fn unmerge_in(&mut self, sheet: usize, range: CellRange) {
        let Some(current) = self.view.workbook().sheets.get(sheet) else {
            return;
        };
        let before = current.merges.clone();
        let after: Vec<CellRange> = before
            .iter()
            .filter(|m| !m.intersects(&range))
            .copied()
            .collect();
        if after.len() == before.len() {
            return;
        }
        self.set_merges(sheet, after.clone());
        self.history.push(Step {
            merges: vec![(sheet, before, after)],
            styles_before: self.view.workbook().styles.len(),
            ..Step::default()
        });
    }

    /// Take away the notes in the range. A threaded comment stays: it changes
    /// only in Excel.
    fn clear_comments_in(&mut self, sheet: usize, range: CellRange) {
        let Some(current) = self.view.workbook().sheets.get(sheet) else {
            return;
        };
        let taken: Vec<CommentStep> = current
            .comments
            .iter()
            .filter(|(at, comment)| range.contains(**at) && !comment.threaded)
            .map(|(at, comment)| (sheet, *at, Some(comment.clone()), None))
            .collect();
        if taken.is_empty() {
            return;
        }
        for (sheet, at, _, _) in &taken {
            self.put_comment(*sheet, *at, None);
        }
        self.history.push(Step {
            comments: taken,
            styles_before: self.view.workbook().styles.len(),
            ..Step::default()
        });
        self.refusal = None;
    }

    // --- Sizes ------------------------------------------------------------------

    /// The digit width the sheet's widths are counted in.
    fn digit(&self) -> f64 {
        let workbook = self.view.workbook();
        let style = workbook.style(0);
        aster_ooxml::xlsx::digit_width(&style.font)
    }

    /// The columns and rows the selection spans.
    pub fn selected_lines(&self, columns: bool) -> (u32, u32) {
        let range = self.view.selection();
        if columns {
            (range.first.col, range.last.col)
        } else {
            (range.first.row, range.last.row)
        }
    }

    /// A column's width in characters, as the dialog shows it.
    pub fn column_chars(&self, col: u32) -> f64 {
        let px = self.view.sheet().map_or(0.0, |s| s.columns.size(col));
        ((px - COLUMN_PADDING) / self.digit()).max(0.0)
    }

    /// The sheet's default column width in characters.
    pub fn default_width_chars(&self) -> f64 {
        let px = self.view.sheet().map_or(0.0, |s| s.columns.default_size());
        ((px - COLUMN_PADDING) / self.digit()).max(0.0)
    }

    /// Give the columns that have no width of their own a width, in
    /// characters. One undo step. Returns whether it changed.
    pub fn set_default_width(&mut self, chars: f64) -> bool {
        self.view.cancel_edit();
        let px = self.chars_to_px(chars);
        let edge = Resize::Column(u32::MAX);
        let sheet = self.view.sheet_index();
        let before = self.size_of(edge);
        if (before - px).abs() < f64::EPSILON {
            return false;
        }
        self.set_size(sheet, edge, px);
        self.history.push(Step {
            sizes: vec![(sheet, edge, before, px)],
            styles_before: self.view.workbook().styles.len(),
            ..Step::default()
        });
        true
    }

    /// A row's height in points.
    pub fn row_points(&self, row: u32) -> f64 {
        self.view.sheet().map_or(0.0, |s| s.row_sizes.size(row)) * 0.75
    }

    /// The width, in pixels, of a column that many characters wide.
    /// What `chars_to_px` made: a width in pixels as characters.
    pub fn px_to_chars(&self, px: f64) -> f64 {
        ((px - COLUMN_PADDING) / self.digit()).max(0.0)
    }

    pub fn chars_to_px(&self, chars: f64) -> f64 {
        (chars * self.digit() + COLUMN_PADDING).round()
    }

    /// Set the size of columns or rows, hidden ones left as they are. One
    /// undo step. Returns whether anything changed.
    pub fn resize_lines(&mut self, sizes: Vec<(Resize, f64)>) -> bool {
        self.view.cancel_edit();
        let sheet = self.view.sheet_index();
        let mut steps = Vec::new();
        for (resize, after) in sizes {
            let before = self.size_of(resize);
            let after = after.max(MIN_SIZE);
            // A hidden line stays hidden.
            if before == 0.0 || (before - after).abs() < f64::EPSILON {
                continue;
            }
            self.set_size(sheet, resize, after);
            steps.push((sheet, resize, before, after));
        }
        if steps.is_empty() {
            return false;
        }
        self.history.push(Step {
            sizes: steps,
            styles_before: self.view.workbook().styles.len(),
            ..Step::default()
        });
        self.refusal = None;
        true
    }

    /// Give the selected columns (`columns`) or rows a size: characters or
    /// points as the dialogs ask them.
    pub fn set_selected_size(&mut self, columns: bool, value: f64) -> Result<bool, SizeRefusal> {
        let (first, last) = self.selected_lines(columns);
        if last - first >= MAX_LINES {
            return Err(SizeRefusal::TooMany);
        }
        let px = if columns {
            self.chars_to_px(value)
        } else {
            value / 0.75
        };
        let sizes = (first..=last)
            .map(|i| {
                (
                    if columns {
                        Resize::Column(i)
                    } else {
                        Resize::Row(i)
                    },
                    px,
                )
            })
            .collect();
        Ok(self.resize_lines(sizes))
    }

    /// Fit the columns or rows to what they show. `first..=last` are the
    /// lines. A line with nothing to measure goes back to the default size.
    /// One undo step.
    pub fn autofit(&mut self, columns: bool, first: u32, last: u32) -> Result<bool, SizeRefusal> {
        if last.saturating_sub(first) >= MAX_LINES {
            return Err(SizeRefusal::TooMany);
        }
        let (fits, default) = {
            let fits = if columns {
                self.view.autofit_widths(first, last)
            } else {
                self.view.autofit_heights(first, last)
            };
            let default = self.view.sheet().map_or(0.0, |s| {
                if columns {
                    s.columns.default_size()
                } else {
                    s.row_sizes.default_size()
                }
            });
            (fits, default)
        };
        let sizes = fits
            .into_iter()
            .map(|(i, fit)| {
                let size = match fit {
                    // A row within a pixel or two of the default keeps it.
                    Some(px) if !columns && (px - default).abs() <= 2.0 => default,
                    Some(px) => px,
                    None => default,
                };
                (
                    if columns {
                        Resize::Column(i)
                    } else {
                        Resize::Row(i)
                    },
                    size,
                )
            })
            .collect();
        Ok(self.resize_lines(sizes))
    }

    /// A double click on a header's edge: the line it belongs to, and all the
    /// selected ones when it is one of them.
    pub fn autofit_edge(&mut self, edge: Resize) -> Result<bool, SizeRefusal> {
        let (columns, index) = match edge {
            Resize::Column(c) => (true, c),
            Resize::Row(r) => (false, r),
        };
        // A press on the edge began a drag; this ends it.
        self.resizing = None;
        let selection = self.view.selection();
        let whole = if columns {
            selection.rows() == MAX_ROWS
        } else {
            selection.cols() == MAX_COLUMNS
        };
        let (first, last) = self.selected_lines(columns);
        if whole && (first..=last).contains(&index) {
            self.autofit(columns, first, last)
        } else {
            self.autofit(columns, index, index)
        }
    }

    // --- Statistics --------------------------------------------------------------

    /// Average, count and sum of the selected cells, as the active cell's
    /// number format shows them; `None` for one cell, for a selection with no
    /// numbers in it, and for one too large to visit.
    pub fn selection_stats(&self) -> Option<StatsLine> {
        let range = self.view.selection();
        let sheet = self.view.sheet()?;
        if range.first == range.last || sheet.merges.contains(&range) {
            return None;
        }
        let stats = self
            .view
            .workbook()
            .statistics(self.view.sheet_index(), range)?;
        if stats.numbers == 0 {
            return None;
        }
        let style = self.active_style();
        let format = &style.format;
        let show = |value: f64| {
            // A date or text format means nothing for a sum.
            if format.is_date() || format.code() == "@" {
                Format::general().number(value, false)
            } else {
                format.number(value, self.view.workbook().date1904)
            }
        };
        Some(StatsLine {
            average: show(stats.average()?),
            count: stats.count.to_string(),
            sum: show(stats.sum),
        })
    }
}

/// The edit a number button makes, if it is one. `Currency` is the
/// accounting format of the language.
pub fn number_edit(tab: &SheetTab, command: Command, language: &str) -> Option<StyleEdit> {
    let lang = Lang::of(language);
    let made = |code: &str| {
        let id = numfmt::builtin_id(code).unwrap_or(UNNUMBERED_FORMAT);
        StyleEdit::Format(id, Arc::new(Format::parse(code)))
    };
    match command {
        Command::Currency => Some(made(&numfmt::accounting(lang))),
        Command::Comma => {
            let (id, code) = numfmt::comma_style();
            Some(StyleEdit::Format(id, Arc::new(Format::parse(code))))
        }
        Command::DecimalMore | Command::DecimalLess => {
            let style = tab.active_style();
            let at = tab.view.selected();
            let shown = tab.view.sheet().and_then(|sheet| {
                match sheet.cell(at) {
                    // A number's digits as General shows them; an empty cell
                    // starts from none.
                    Some(cell) => tab.view.workbook().display(cell).map(|d| d.text),
                    None => Some("0".to_owned()),
                }
            });
            numfmt::change_decimals(
                style.format.code(),
                command == Command::DecimalMore,
                shown.as_deref(),
            )
            .map(|code| made(&code))
        }
        _ => None,
    }
}
