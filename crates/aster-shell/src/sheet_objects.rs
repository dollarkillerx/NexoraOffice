//! Pictures and charts on a sheet: selecting, moving, resizing, deleting,
//! copying, putting in a picture or a chart made from cells, and changing a
//! chart. Everything is one undo step, and what saving writes follows from
//! comparing the sheet's pictures with those the file has.
//!
//! The geometry lives in `aster_sheets::object`, the making and changing of
//! charts in `aster_sheets::chart_make`, the frame and the handles in
//! `aster_surface::sheet_view`, and the writing in `aster_ooxml`. This
//! module joins them to the tab: the history, the dirty marks and the
//! clipboard.
//!
//! * A press on an object selects it and starts a drag; the drag only shows
//!   a ghost, and the release commits the new place as one step. A press
//!   that did not move (under [`DRAG_SLOP`] pixels) changes nothing.
//! * Every command refuses while an input method composes
//!   ([`ObjectError::Composing`]) and when nothing is selected
//!   ([`ObjectError::NothingSelected`]); the refusals are values, the window
//!   words them.
//! * Undo and redo swap the sheet's whole list of pictures (cheap: the
//!   images are shared) and drop the selection.
//! * For saving the tab keeps, per sheet of the file, the pictures as the
//!   file has them ([`ObjectState`]); [`drawing_changes`] compares them
//!   with the sheet's now. Rows and columns inserted or deleted move that
//!   copy as they move the file's anchors.
//!
//! Charts copy between workbooks as they are: their ranges name sheets, so
//! a chart pasted into a workbook without a sheet of that name shows
//! nothing until its data is chosen again.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use aster_ooxml::xlsx_save::{DrawingSave, drawing_changes};
use aster_sheets::chart::LegendPos;
use aster_sheets::chart_make::{
    self, AxisRole, ChartError, ChartKind, ChartStyle, TitleSet, axis_title, has_axis,
    has_data_labels, set_axis_title, set_data_labels, set_kind, set_legend, set_style, set_title,
};
use aster_sheets::object::{self, Grip, Rect};
use aster_sheets::structure::Lines;
use aster_sheets::{Anchor, CellRef, Picture, Placement, Workbook};

use crate::office::{SheetTab, Step};

/// How far the pointer must move, logical pixels, before a press on an
/// object is a drag.
pub const DRAG_SLOP: f64 = 3.0;
/// What an arrow key moves a selected object by, and with Shift.
pub const NUDGE: f64 = 1.0;
pub const NUDGE_BIG: f64 = 10.0;
/// The size of a new chart, logical pixels: Excel's own default.
pub const CHART_SIZE: (f64, f64) = (480.0, 288.0);

/// Why an object command was not carried out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ObjectError {
    /// No picture or chart is selected.
    NothingSelected,
    /// An input method is composing text.
    Composing,
    /// The chart cannot be made or changed.
    Chart(ChartError),
    /// The selected object is a picture, not a chart.
    NotAChart,
    /// The file is no picture the window can show.
    BadPicture,
    /// Nothing was copied.
    NothingToPaste,
}

impl From<ChartError> for ObjectError {
    fn from(err: ChartError) -> Self {
        ObjectError::Chart(err)
    }
}

/// A change to the selected chart.
#[derive(Debug, Clone, PartialEq)]
pub enum ChartOp {
    Kind(ChartKind),
    SwitchRowsColumns,
    /// The range as typed in the "Select Data" dialog.
    Data(String),
    Title(TitleSet),
    Legend(Option<LegendPos>),
    DataLabels(bool),
    AxisTitle(AxisRole, Option<String>),
    Style(ChartStyle),
}

/// What the menus and the status bar need to know of the selection.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ObjectInfo {
    /// A picture or chart is selected.
    pub selected: bool,
    pub name: String,
    pub chart: bool,
    /// The chart can be changed here; when it cannot, why.
    pub editable: bool,
    pub blocked: Option<ChartError>,
    pub kind: Option<ChartKind>,
    pub title_on: bool,
    pub title: String,
    /// `None` for no legend.
    pub legend: Option<LegendPos>,
    pub labels_on: bool,
    pub has_axes: bool,
    pub h_title: Option<String>,
    pub v_title: Option<String>,
    pub data: String,
}

/// What a drag in progress started from.
#[derive(Debug, Clone)]
struct Drag {
    sheet: usize,
    id: u64,
    grip: Grip,
    frame: Rect,
    /// Where the press was, sheet space.
    from: (f64, f64),
    moved: bool,
    ghost: Rect,
}

/// The tab's record of what the file holds of its pictures, and the drag
/// in progress.
#[derive(Debug, Default)]
pub struct ObjectState {
    /// By the sheet's number in the file: its pictures as the file has them.
    base: BTreeMap<usize, Vec<Picture>>,
    drag: Option<Drag>,
}

impl ObjectState {
    /// The pictures of every sheet of a workbook just read.
    pub fn of(book: &Workbook) -> Self {
        Self {
            base: book
                .sheets
                .iter()
                .enumerate()
                .map(|(i, s)| (i, s.pictures.clone()))
                .collect(),
            drag: None,
        }
    }

    /// What saving writes of the drawings: per sheet (by its index now),
    /// the difference to the file.
    pub fn drawings(
        &self,
        origins: &[Option<usize>],
        book: &Workbook,
    ) -> BTreeMap<usize, DrawingSave> {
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

    /// A workbook was written: what it held is the file now, and its sheets
    /// are numbered as they are in the workbook.
    pub fn saved(&mut self, written: &Workbook, origins: &[Option<usize>]) {
        let none = Vec::new();
        let base = written
            .sheets
            .iter()
            .enumerate()
            .map(|(i, sheet)| {
                let old = origins
                    .get(i)
                    .copied()
                    .flatten()
                    .and_then(|file| self.base.get(&file))
                    .unwrap_or(&none);
                (i, object::after_save(old, &sheet.pictures))
            })
            .collect();
        self.base = base;
    }

    /// Rows or columns of a sheet (by its number in the file) were inserted
    /// or deleted: the file's anchors move with them.
    pub fn moved(&mut self, file_sheet: usize, lines: &Lines) {
        if let Some(pictures) = self.base.get_mut(&file_sheet) {
            for picture in pictures {
                object::moved_by_lines(picture, lines);
            }
        }
    }

    /// Whether a drag is going on.
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }
}

/// What was copied: one picture or chart, to be put on any sheet of any
/// workbook of this run.
static CLIP: Mutex<Option<Picture>> = Mutex::new(None);

/// Forget the copied object: a copy of cells came after it.
pub fn forget_clip() {
    if let Ok(mut clip) = CLIP.lock() {
        *clip = None;
    }
}

/// Whether an object is waiting to be pasted.
pub fn has_clip() -> bool {
    CLIP.lock().is_ok_and(|clip| clip.is_some())
}

impl SheetTab {
    // --- Reading the selection ---

    /// The picture or chart selected, as an index of the active sheet's
    /// pictures.
    pub fn selected_object(&self) -> Option<usize> {
        self.view.selected_object()
    }

    fn picture(&self, index: usize) -> Option<&Picture> {
        self.view.sheet()?.pictures.get(index)
    }

    /// What the menus need: whether something is selected and what can be
    /// done to it.
    pub fn object_info(&self) -> ObjectInfo {
        let Some(index) = self.selected_object() else {
            return ObjectInfo::default();
        };
        let Some(picture) = self.picture(index) else {
            return ObjectInfo::default();
        };
        let mut info = ObjectInfo {
            selected: true,
            name: picture.name.clone(),
            ..ObjectInfo::default()
        };
        let Some(chart) = &picture.chart else {
            return info;
        };
        info.chart = true;
        match Workbook::check_editable(chart) {
            Ok(()) => info.editable = true,
            Err(err) => info.blocked = Some(err),
        }
        info.kind = ChartKind::of(chart);
        info.title_on = chart.title.is_some();
        info.title = chart.title.clone().unwrap_or_default();
        info.legend = chart.legend;
        info.labels_on = has_data_labels(chart);
        info.has_axes =
            has_axis(chart, AxisRole::Horizontal) || has_axis(chart, AxisRole::Vertical);
        info.h_title = axis_title(chart, AxisRole::Horizontal).map(str::to_owned);
        info.v_title = axis_title(chart, AxisRole::Vertical).map(str::to_owned);
        info.data = self
            .view
            .workbook()
            .chart_data_text(chart)
            .unwrap_or_default();
        info
    }

    fn require_selected(&self) -> Result<usize, ObjectError> {
        self.check_idle()?;
        self.selected_object().ok_or(ObjectError::NothingSelected)
    }

    fn check_idle(&self) -> Result<(), ObjectError> {
        if self.view.is_composing() {
            Err(ObjectError::Composing)
        } else {
            Ok(())
        }
    }

    // --- Taking and leaving the selection ---

    /// Leave the selected object: the cell selection is what is left.
    pub fn clear_object_selection(&mut self) -> bool {
        self.objects.drag = None;
        let had = self.view.selected_object().is_some();
        self.view.select_object(None);
        had
    }

    /// Select the picture at this index of the active sheet.
    pub fn select_object(&mut self, index: usize) -> bool {
        if self.picture(index).is_none() {
            return false;
        }
        self.view.select_object(Some(index));
        true
    }

    /// Tab (or Shift+Tab) with an object selected: the next one in the
    /// order they are drawn, wrapping round.
    pub fn select_next_object(&mut self, back: bool) -> bool {
        let count = self.view.sheet().map_or(0, |s| s.pictures.len());
        let Some(current) = self.selected_object() else {
            return false;
        };
        if count < 2 {
            return false;
        }
        let next = if back {
            (current + count - 1) % count
        } else {
            (current + 1) % count
        };
        self.view.select_object(Some(next));
        true
    }

    // --- The pointer ---

    /// A press (physical pixels). If it is on an object (or a handle of the
    /// selected one) that object is selected and a drag begins; returns
    /// whether it was. A press elsewhere leaves the object alone: the
    /// caller clears the selection and goes on with the cells.
    pub fn press_object(&mut self, x: f64, y: f64) -> bool {
        if self.view.is_editing() || self.view.is_composing() {
            return false;
        }
        let Some((index, grip)) = self.view.object_hit(x, y) else {
            return false;
        };
        let (Some(frame), Some(at), Some(picture)) = (
            self.view.object_frame(index),
            self.view.sheet_point(x, y),
            self.picture(index),
        ) else {
            return false;
        };
        self.objects.drag = Some(Drag {
            sheet: self.view.sheet_index(),
            id: picture.id,
            grip,
            frame,
            from: at,
            moved: false,
            ghost: frame,
        });
        self.view.select_object(Some(index));
        true
    }

    /// The pointer moved with the button down: the ghost follows. Returns
    /// whether anything on screen changed.
    pub fn drag_object(&mut self, x: f64, y: f64, keep_ratio: bool) -> bool {
        let Some(at) = self.view.sheet_point(x, y) else {
            return false;
        };
        let Some(drag) = &mut self.objects.drag else {
            return false;
        };
        let (dx, dy) = (at.0 - drag.from.0, at.1 - drag.from.1);
        if !drag.moved && dx.hypot(dy) < DRAG_SLOP {
            return false;
        }
        drag.moved = true;
        let ghost = object::dragged(drag.frame, drag.grip, dx, dy, keep_ratio);
        drag.ghost = ghost;
        self.view.set_object_ghost(Some(ghost));
        true
    }

    /// The button went up: a drag that moved becomes one step. Returns
    /// whether the sheet changed.
    pub fn release_object(&mut self) -> bool {
        let Some(drag) = self.objects.drag.take() else {
            return false;
        };
        self.view.set_object_ghost(None);
        if !drag.moved || self.view.is_composing() {
            return false;
        }
        let Some(position) = self
            .view
            .workbook()
            .sheets
            .get(drag.sheet)
            .and_then(|s| s.pictures.iter().position(|p| p.id == drag.id))
        else {
            return false;
        };
        self.change_pictures(drag.sheet, |sheet_pictures, book| {
            let sheet = &book.sheets[drag.sheet];
            let picture = &mut sheet_pictures[position];
            picture.placement = object::placed(sheet, &picture.placement, drag.ghost);
        })
    }

    /// Abandon a drag (Esc during it).
    pub fn cancel_object_drag(&mut self) -> bool {
        let was = self.objects.drag.take().is_some();
        self.view.set_object_ghost(None);
        was
    }

    // --- Changing the pictures ---

    /// The sheet's pictures after `edit`, as one step. `edit` gets the
    /// pictures and the workbook as it was (for the geometry). Returns
    /// whether anything changed.
    fn change_pictures(
        &mut self,
        sheet: usize,
        edit: impl FnOnce(&mut Vec<Picture>, &Workbook),
    ) -> bool {
        let Some(before) = self
            .view
            .workbook()
            .sheets
            .get(sheet)
            .map(|s| s.pictures.clone())
        else {
            return false;
        };
        let mut after = before.clone();
        edit(&mut after, self.view.workbook());
        if after == before {
            return false;
        }
        self.put_pictures(sheet, after.clone());
        self.refusal = None;
        self.history.push(Step::of_pictures(sheet, before, after));
        true
    }

    /// Put these pictures on a sheet (undo, redo and every step).
    pub(crate) fn put_pictures(&mut self, sheet: usize, pictures: Vec<Picture>) {
        if let Some(target) = self.view.pictures_mut(sheet) {
            *target = pictures;
        }
        // What was selected may be gone or elsewhere in the list.
        let count = self
            .view
            .workbook()
            .sheets
            .get(sheet)
            .map_or(0, |s| s.pictures.len());
        if self.view.selected_object().is_some_and(|i| i >= count) {
            self.view.select_object(None);
        }
    }

    /// The selection after undo or redo: none.
    pub(crate) fn objects_undone(&mut self) {
        self.objects.drag = None;
        self.view.set_object_ghost(None);
        self.view.select_object(None);
    }

    /// Move the selected object by this much, logical pixels.
    pub fn nudge_object(&mut self, dx: f64, dy: f64) -> Result<bool, ObjectError> {
        let index = self.require_selected()?;
        let sheet = self.view.sheet_index();
        Ok(self.change_pictures(sheet, |pictures, book| {
            let target = &book.sheets[sheet];
            let picture = &mut pictures[index];
            let frame = object::placement_rect(target, &picture.placement);
            let moved = Rect::new(
                (frame.x + dx).max(0.0),
                (frame.y + dy).max(0.0),
                frame.w,
                frame.h,
            );
            picture.placement = object::placed(target, &picture.placement, moved);
        }))
    }

    /// Take the selected object off the sheet.
    pub fn delete_object(&mut self) -> Result<(), ObjectError> {
        let index = self.require_selected()?;
        let sheet = self.view.sheet_index();
        self.change_pictures(sheet, |pictures, _| {
            pictures.remove(index);
        });
        self.view.select_object(None);
        Ok(())
    }

    // --- The clipboard ---

    /// Copy the selected object.
    pub fn copy_object(&mut self) -> Result<(), ObjectError> {
        let index = self.require_selected()?;
        let picture = self
            .picture(index)
            .cloned()
            .ok_or(ObjectError::NothingSelected)?;
        if let Ok(mut clip) = CLIP.lock() {
            *clip = Some(picture);
        }
        Ok(())
    }

    /// Cut: copy, then take it off the sheet (one step).
    pub fn cut_object(&mut self) -> Result<(), ObjectError> {
        self.copy_object()?;
        self.delete_object()
    }

    /// Put the copied object on the active sheet at the active cell, as
    /// one step; it is selected.
    pub fn paste_object(&mut self) -> Result<(), ObjectError> {
        self.check_idle()?;
        let copied = CLIP
            .lock()
            .ok()
            .and_then(|clip| clip.clone())
            .ok_or(ObjectError::NothingToPaste)?;
        let sheet = self.view.sheet_index();
        let at = self.view.selected();
        let mut fresh = copied.duplicate();
        // The same size, with its top left corner at the active cell.
        let size = {
            let book = self.view.workbook();
            let frame = book
                .sheets
                .get(sheet)
                .map(|s| object::placement_rect(s, &copied.placement))
                .unwrap_or(Rect::new(0.0, 0.0, 100.0, 100.0));
            (frame.w, frame.h)
        };
        let count = self.change_and_count(sheet, |pictures, book| {
            let target = &book.sheets[sheet];
            let corner = object::placement_rect(
                target,
                &Placement::OneCell {
                    from: Anchor {
                        cell: at,
                        dx: 0.0,
                        dy: 0.0,
                    },
                    width: 1.0,
                    height: 1.0,
                },
            );
            let frame = Rect::new(corner.x, corner.y, size.0, size.1);
            fresh.placement = object::placed(target, &fresh.placement, frame);
            pictures.push(fresh);
        });
        if let Some(count) = count {
            self.view.select_object(Some(count - 1));
        }
        Ok(())
    }

    /// [`Self::change_pictures`], giving the new number of pictures when
    /// something changed.
    fn change_and_count(
        &mut self,
        sheet: usize,
        edit: impl FnOnce(&mut Vec<Picture>, &Workbook),
    ) -> Option<usize> {
        self.change_pictures(sheet, edit).then(|| {
            self.view
                .workbook()
                .sheets
                .get(sheet)
                .map_or(0, |s| s.pictures.len())
        })
    }

    // --- Putting in pictures and charts ---

    /// A picture of `size` pixels (PNG or JPEG bytes) at the active cell,
    /// its own size brought down to fit the visible area. `name` is the
    /// word before its number ("Picture").
    pub fn insert_picture(
        &mut self,
        bytes: Arc<[u8]>,
        size: (u32, u32),
        name: &str,
    ) -> Result<(), ObjectError> {
        self.check_idle()?;
        if size.0 == 0 || size.1 == 0 {
            return Err(ObjectError::BadPicture);
        }
        let sheet = self.view.sheet_index();
        let at = self.view.selected();
        let room = self.view.visible_room();
        let (width, height) = object::fitted((f64::from(size.0), f64::from(size.1)), room);
        let title = self
            .view
            .sheet()
            .map(|s| object::free_name(s, name))
            .unwrap_or_else(|| name.to_owned());
        let picture = Picture::new(
            Placement::OneCell {
                from: Anchor {
                    cell: at,
                    dx: 0.0,
                    dy: 0.0,
                },
                width,
                height,
            },
            Some(bytes),
            title,
            None,
        );
        let count = self.change_and_count(sheet, |pictures, _| pictures.push(picture));
        if let Some(count) = count {
            self.view.select_object(Some(count - 1));
        }
        Ok(())
    }

    /// A chart of `kind` over the selected cells (the data around the
    /// active cell when it is one), in the middle of the visible area.
    pub fn insert_chart(&mut self, kind: ChartKind, name: &str) -> Result<(), ObjectError> {
        self.check_idle()?;
        let sheet = self.view.sheet_index();
        let selection = self.view.selection();
        let chart = self
            .view
            .workbook()
            .make_chart(sheet, selection, kind, None)?;
        let (ox, oy) = self.view.visible_origin();
        let (rw, rh) = self.view.visible_room();
        let (w, h) = (
            CHART_SIZE.0.min(rw.max(120.0)),
            CHART_SIZE.1.min(rh.max(80.0)),
        );
        let frame = Rect::new(
            ox + ((rw - w) / 2.0).max(0.0),
            oy + ((rh - h) / 2.0).max(0.0),
            w,
            h,
        );
        let title = self
            .view
            .sheet()
            .map(|s| object::free_name(s, name))
            .unwrap_or_else(|| name.to_owned());
        let count = self.change_and_count(sheet, |pictures, book| {
            let like = Placement::TwoCell {
                from: Anchor::default(),
                to: Anchor::default(),
            };
            let placement = object::placed(&book.sheets[sheet], &like, frame);
            pictures.push(Picture::new(
                placement,
                None,
                title,
                Some(chart_make::shared(chart)),
            ));
        });
        if let Some(count) = count {
            self.view.select_object(Some(count - 1));
        }
        Ok(())
    }

    /// A chart of `kind` over `data` (a block on sheet `data_sheet`, or
    /// several areas of it that line up) put on the cells `place` covers, as
    /// one step. `by_rows` forces the direction of the series. The chart is
    /// selected.
    pub fn insert_chart_placed(
        &mut self,
        kind: ChartKind,
        name: &str,
        data_sheet: usize,
        data: &[aster_sheets::CellRange],
        by_rows: Option<bool>,
        place: aster_sheets::CellRange,
    ) -> Result<(), ObjectError> {
        self.check_idle()?;
        let sheet = self.view.sheet_index();
        let book = self.view.workbook();
        let chart = match data {
            [one] => book.make_chart(data_sheet, *one, kind, by_rows)?,
            many => book.make_chart_areas(data_sheet, many, kind, by_rows)?,
        };
        let title = self
            .view
            .sheet()
            .map(|s| object::free_name(s, name))
            .unwrap_or_else(|| name.to_owned());
        let end = CellRef::new(
            (place.last.row + 1).min(aster_sheets::MAX_ROWS - 1),
            (place.last.col + 1).min(aster_sheets::MAX_COLUMNS - 1),
        );
        let placement = Placement::TwoCell {
            from: Anchor {
                cell: place.first,
                dx: 0.0,
                dy: 0.0,
            },
            to: Anchor {
                cell: end,
                dx: 0.0,
                dy: 0.0,
            },
        };
        let count = self.change_and_count(sheet, |pictures, _| {
            pictures.push(Picture::new(
                placement,
                None,
                title,
                Some(chart_make::shared(chart)),
            ));
        });
        if let Some(count) = count {
            self.view.select_object(Some(count - 1));
        }
        Ok(())
    }

    // --- Changing a chart ---

    /// The selected chart changed as `op` says, as one step.
    pub fn change_chart(&mut self, op: ChartOp) -> Result<(), ObjectError> {
        let index = self.require_selected()?;
        let sheet = self.view.sheet_index();
        let chart = self
            .picture(index)
            .and_then(|p| p.chart.clone())
            .ok_or(ObjectError::NotAChart)?;
        let book = self.view.workbook();
        let changed = match &op {
            ChartOp::Kind(kind) => set_kind(&chart, *kind),
            ChartOp::SwitchRowsColumns => book.switch_chart_rows_columns(&chart),
            ChartOp::Data(text) => book.set_chart_data(&chart, sheet, text),
            ChartOp::Title(title) => set_title(&chart, title),
            ChartOp::Legend(position) => set_legend(&chart, *position),
            ChartOp::DataLabels(on) => set_data_labels(&chart, *on),
            ChartOp::AxisTitle(role, text) => set_axis_title(&chart, *role, text.as_deref()),
            ChartOp::Style(style) => set_style(&chart, *style),
        }?;
        self.change_pictures(sheet, |pictures, _| {
            pictures[index].chart = Some(chart_make::shared(changed));
        });
        Ok(())
    }

    /// The cell a new object would be put at, for tests and the window.
    pub fn object_anchor_cell(&self) -> CellRef {
        self.view.selected()
    }
}

#[cfg(test)]
mod tests {
    use aster_sheets::{Cell, CellStyle, SheetBuilder, SheetKind, Value};

    use super::*;
    use crate::theme;

    pub(crate) fn tab() -> SheetTab {
        let mut sheet = SheetBuilder::new("数据", SheetKind::Worksheet);
        sheet.push(0, Cell::new(1, Value::Text("金额".into())));
        for (i, (name, n)) in [("北", 10.0), ("南", 30.0), ("东", 20.0)]
            .iter()
            .enumerate()
        {
            let row = i as u32 + 1;
            sheet.push(row, Cell::new(0, Value::Text((*name).into())));
            sheet.push(row, Cell::new(1, Value::Number(*n)));
        }
        let workbook = Workbook {
            sheets: vec![sheet.finish()],
            styles: vec![CellStyle::default()],
            ..Workbook::default()
        };
        let tokens = theme::Tokens::of(theme::ThemeMode::Light);
        let mut tab = SheetTab::new(workbook, Arc::new(Vec::new()), None, &tokens);
        tab.view.resize(900, 600, 1.0);
        tab
    }

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

    fn with_picture(tab: &mut SheetTab) {
        tab.insert_picture(Arc::from(PNG), (200, 100), "Picture")
            .unwrap();
    }

    fn pictures(tab: &SheetTab) -> Vec<Picture> {
        tab.view.sheet().unwrap().pictures.clone()
    }

    #[test]
    fn a_picture_is_put_at_the_active_cell_and_undone_as_one_step() {
        let mut tab = tab();
        tab.view.select(CellRef::new(2, 3));
        with_picture(&mut tab);
        let p = pictures(&tab);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].name, "Picture 1");
        assert!(matches!(
            p[0].placement,
            Placement::OneCell { from, width, height }
                if from.cell == CellRef::new(2, 3) && width == 200.0 && height == 100.0
        ));
        assert_eq!(tab.selected_object(), Some(0));
        assert!(tab.history.can_undo());
        tab.undo();
        assert!(pictures(&tab).is_empty());
        assert_eq!(tab.selected_object(), None);
        tab.redo();
        assert_eq!(pictures(&tab).len(), 1);
    }

    #[test]
    fn a_big_picture_is_brought_down_to_the_visible_area() {
        let mut tab = tab();
        tab.insert_picture(Arc::from(PNG), (4000, 1000), "Picture")
            .unwrap();
        let p = pictures(&tab);
        let Placement::OneCell { width, height, .. } = p[0].placement else {
            panic!("one cell");
        };
        let room = tab.view.visible_room();
        assert!(width <= room.0 && height <= room.1);
        assert!((width / height - 4.0).abs() < 0.05);
    }

    #[test]
    fn a_chart_is_made_from_the_data_around_the_cell() {
        let mut tab = tab();
        tab.view.select(CellRef::new(1, 1));
        tab.insert_chart(ChartKind::Column, "Chart").unwrap();
        let p = pictures(&tab);
        assert_eq!(p.len(), 1);
        let chart = p[0].chart.clone().unwrap();
        assert_eq!(chart.plots[0].series.len(), 1);
        assert_eq!(ChartKind::of(&chart), Some(ChartKind::Column));
        assert!(matches!(p[0].placement, Placement::TwoCell { .. }));
        let info = tab.object_info();
        assert!(info.selected && info.chart && info.editable);
        assert_eq!(info.data, "数据!$A$1:$B$4");
    }

    #[test]
    fn a_chart_of_nothing_is_refused_with_a_reason() {
        let mut tab = tab();
        tab.view.select(CellRef::new(30, 30));
        assert_eq!(
            tab.insert_chart(ChartKind::Pie, "Chart"),
            Err(ObjectError::Chart(ChartError::Empty))
        );
        assert!(pictures(&tab).is_empty());
        assert!(!tab.history.can_undo());
    }

    #[test]
    fn a_press_a_drag_and_a_release_move_the_object_in_one_step() {
        let mut tab = tab();
        with_picture(&mut tab);
        tab.clear_object_selection();
        let frame = tab.view.object_frame(0).unwrap();
        let header = 36.0;
        let (x, y) = (header + frame.x + 20.0, 22.0 + frame.y + 20.0);
        let before = pictures(&tab);
        assert!(tab.press_object(x, y));
        assert!(tab.drag_object(x + 40.0, y + 30.0, false));
        // Nothing is written until the button goes up.
        assert_eq!(pictures(&tab), before);
        assert_eq!(tab.history.depth(), 1);
        assert!(tab.release_object());
        assert_eq!(tab.history.depth(), 2);
        let moved = tab.view.object_frame(0).unwrap();
        assert!(
            (moved.x - frame.x - 40.0).abs() < 1.5,
            "{moved:?} {frame:?}"
        );
        assert!((moved.y - frame.y - 30.0).abs() < 1.5);
        assert_eq!((moved.w, moved.h), (frame.w, frame.h));
        tab.undo();
        let back = tab.view.object_frame(0).unwrap();
        assert!((back.x - frame.x).abs() < 0.01 && (back.y - frame.y).abs() < 0.01);
    }

    #[test]
    fn a_click_that_does_not_move_changes_nothing() {
        let mut tab = tab();
        with_picture(&mut tab);
        tab.clear_object_selection();
        let frame = tab.view.object_frame(0).unwrap();
        let (x, y) = (36.0 + frame.x + 20.0, 22.0 + frame.y + 20.0);
        assert!(tab.press_object(x, y));
        assert!(!tab.drag_object(x + 1.0, y + 1.0, false));
        assert!(!tab.release_object());
        assert_eq!(tab.selected_object(), Some(0));
        assert_eq!(tab.history.depth(), 1);
    }

    #[test]
    fn a_handle_resizes_and_shift_keeps_the_shape() {
        let mut tab = tab();
        with_picture(&mut tab);
        let frame = tab.view.object_frame(0).unwrap();
        // The south east handle of the selected picture.
        let (x, y) = (36.0 + frame.right(), 22.0 + frame.bottom());
        assert!(tab.press_object(x, y));
        assert!(tab.drag_object(x + 100.0, y + 10.0, true));
        assert!(tab.release_object());
        let now = tab.view.object_frame(0).unwrap();
        assert!((now.w / now.h - frame.w / frame.h).abs() < 0.05, "{now:?}");
        assert!(now.w > frame.w);
    }

    #[test]
    fn arrows_nudge_and_delete_removes_and_each_is_a_step() {
        let mut tab = tab();
        with_picture(&mut tab);
        let before = tab.view.object_frame(0).unwrap();
        assert_eq!(tab.nudge_object(NUDGE_BIG, 0.0), Ok(true));
        assert_eq!(tab.nudge_object(0.0, NUDGE), Ok(true));
        let now = tab.view.object_frame(0).unwrap();
        assert!((now.x - before.x - 10.0).abs() < 0.5);
        assert!((now.y - before.y - 1.0).abs() < 0.5);
        assert_eq!(tab.history.depth(), 3);
        tab.delete_object().unwrap();
        assert!(pictures(&tab).is_empty());
        tab.undo();
        assert_eq!(pictures(&tab).len(), 1);
    }

    #[test]
    fn nothing_selected_and_composing_refuse() {
        let mut tab = tab();
        assert_eq!(tab.delete_object(), Err(ObjectError::NothingSelected));
        assert_eq!(
            tab.change_chart(ChartOp::DataLabels(true)),
            Err(ObjectError::NothingSelected)
        );
        with_picture(&mut tab);
        assert_eq!(
            tab.change_chart(ChartOp::DataLabels(true)),
            Err(ObjectError::NotAChart)
        );
        tab.view
            .begin_edit(aster_surface::cell_editor::EditMode::Edit, None);
        tab.view
            .ime(aster_surface::text_surface::ImeEvent::Preedit {
                text: "ni".into(),
                cursor: Some((2, 2)),
            });
        assert!(tab.view.is_composing());
        {
            assert_eq!(tab.delete_object(), Err(ObjectError::Composing));
            assert_eq!(
                tab.insert_picture(Arc::from(PNG), (10, 10), "Picture"),
                Err(ObjectError::Composing)
            );
        }
    }

    #[test]
    fn copy_and_paste_put_a_second_object_with_its_own_identity() {
        let mut tab = tab();
        tab.view.select(CellRef::new(1, 1));
        tab.insert_chart(ChartKind::Line, "Chart").unwrap();
        tab.copy_object().unwrap();
        tab.clear_object_selection();
        tab.view.select(CellRef::new(10, 5));
        tab.paste_object().unwrap();
        let p = pictures(&tab);
        assert_eq!(p.len(), 2);
        assert_ne!(p[0].id, p[1].id);
        assert_eq!(p[0].chart, p[1].chart);
        assert_eq!(tab.selected_object(), Some(1));
        let Placement::TwoCell { from, .. } = p[1].placement else {
            panic!("two cell");
        };
        assert_eq!(from.cell, CellRef::new(10, 5));
        // Cut takes it off and a paste brings a copy back.
        tab.cut_object().unwrap();
        assert_eq!(pictures(&tab).len(), 1);
        tab.paste_object().unwrap();
        assert_eq!(pictures(&tab).len(), 2);
        forget_clip();
        assert_eq!(tab.paste_object(), Err(ObjectError::NothingToPaste));
    }

    #[test]
    fn every_chart_change_is_one_step_and_undoes() {
        let mut tab = tab();
        tab.view.select(CellRef::new(1, 1));
        tab.insert_chart(ChartKind::Column, "Chart").unwrap();
        let depth = tab.history.depth();
        let ops = [
            ChartOp::Kind(ChartKind::Pie),
            ChartOp::SwitchRowsColumns,
            ChartOp::Title(TitleSet::Text("销售".into())),
            ChartOp::Legend(Some(LegendPos::Top)),
            ChartOp::DataLabels(true),
            ChartOp::Style(ChartStyle::Mono(2)),
            ChartOp::Data("A1:B3".into()),
        ];
        for (i, op) in ops.into_iter().enumerate() {
            tab.change_chart(op.clone())
                .unwrap_or_else(|e| panic!("{op:?}: {e:?}"));
            assert_eq!(tab.history.depth(), depth + i + 1, "{op:?}");
        }
        let info = tab.object_info();
        assert_eq!(info.title, "销售");
        assert_eq!(info.legend, Some(LegendPos::Top));
        assert!(info.labels_on);
        assert_eq!(info.kind, Some(ChartKind::Pie));
        assert_eq!(info.data, "数据!$A$1:$B$3");
        // A pie has no axes to title.
        assert_eq!(
            tab.change_chart(ChartOp::AxisTitle(AxisRole::Vertical, Some("x".into()))),
            Err(ObjectError::Chart(ChartError::NoAxes))
        );
        assert_eq!(
            tab.change_chart(ChartOp::Data("nonsense".into())),
            Err(ObjectError::Chart(ChartError::BadRange))
        );
        assert_eq!(
            tab.change_chart(ChartOp::Data("Nope!A1:B2".into())),
            Err(ObjectError::Chart(ChartError::UnknownSheet("Nope".into())))
        );
        let after = tab.history.depth();
        tab.select_object(0);
        for _ in depth..after {
            tab.undo();
        }
        assert_eq!(tab.history.depth(), depth);
    }

    #[test]
    fn tab_walks_through_the_objects_and_wraps() {
        let mut tab = tab();
        with_picture(&mut tab);
        with_picture(&mut tab);
        with_picture(&mut tab);
        tab.select_object(2);
        assert!(tab.select_next_object(false));
        assert_eq!(tab.selected_object(), Some(0));
        assert!(tab.select_next_object(true));
        assert_eq!(tab.selected_object(), Some(2));
        assert!(tab.clear_object_selection());
        assert!(!tab.select_next_object(false));
    }

    #[test]
    fn what_changed_since_the_file_is_what_saving_writes() {
        let mut tab = tab();
        assert!(tab.save_changes_for_tests().drawings.is_empty());
        with_picture(&mut tab);
        let drawings = tab.save_changes_for_tests().drawings;
        assert_eq!(drawings.len(), 1);
        assert_eq!(drawings[&0].edits.len(), 1);
        tab.undo();
        assert!(tab.save_changes_for_tests().drawings.is_empty());
    }

    #[test]
    fn objects_are_saved_reopened_and_changed_again_across_saves() {
        use crate::office::{Loaded, load};
        use aster_surface::cell_editor::EditMode;

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("图.xlsx");
        std::fs::write(&file, crate::office::blank_workbook("fr")).unwrap();
        let Ok(Loaded::Workbook(workbook, source)) = load(&file) else {
            panic!("a blank workbook loads");
        };
        let tokens = theme::Tokens::of(theme::ThemeMode::Light);
        let mut tab = SheetTab::new(workbook, source, Some(file.clone()), &tokens);
        tab.view.resize(900, 600, 1.0);
        for (cell, text) in [
            ("A1", "n"),
            ("B1", "v"),
            ("A2", "x"),
            ("B2", "4"),
            ("A3", "y"),
            ("B3", "9"),
        ] {
            tab.view.select(CellRef::parse(cell).unwrap());
            tab.view.begin_edit(EditMode::Enter, Some(text.into()));
            tab.commit("fr");
        }
        let save = |tab: &mut SheetTab| {
            let job = tab.begin_save().unwrap();
            let written = job.write(&file).unwrap();
            tab.finish_save(&job, &file, Some(written));
        };
        tab.view.select(CellRef::parse("A1").unwrap());
        tab.insert_chart(ChartKind::Bar, "Chart").unwrap();
        tab.insert_picture(Arc::from(PNG_1X1), (1, 1), "Picture")
            .unwrap();
        save(&mut tab);
        // Read back with the real reader.
        let Ok(Loaded::Workbook(again, _)) = load(&file) else {
            panic!("the saved file loads");
        };
        let p = &again.sheets[0].pictures;
        assert_eq!(p.len(), 2);
        assert!(p[0].chart.is_some() && p[1].image.is_some());
        // Nothing left to write; then a move and a delete write only those.
        assert!(tab.save_changes_for_tests().drawings.is_empty());
        tab.select_object(0);
        tab.nudge_object(25.0, 0.0).unwrap();
        tab.select_object(1);
        tab.delete_object().unwrap();
        save(&mut tab);
        let Ok(Loaded::Workbook(third, _)) = load(&file) else {
            panic!("the file loads again");
        };
        let p = &third.sheets[0].pictures;
        assert_eq!(p.len(), 1);
        assert!(p[0].chart.is_some());
        let now = tab.view.object_frame(0).unwrap();
        let read = object::placement_rect(&third.sheets[0], &p[0].placement);
        assert!((now.x - read.x).abs() < 0.01, "{now:?} {read:?}");
        assert!(tab.save_changes_for_tests().drawings.is_empty());
        // A row put in above the data moves the chart's ranges and its place;
        // the sheet is not refused for holding a chart.
        tab.view.select(CellRef::parse("A1").unwrap());
        tab.change_lines(false, true).unwrap();
        let chart = tab.view.sheet().unwrap().pictures[0].chart.clone().unwrap();
        let text = tab.view.workbook().chart_data_text(&chart).unwrap();
        assert!(text.ends_with("$A$2:$B$4"), "{text}");
        let placed = tab.view.object_frame(0).unwrap();
        save(&mut tab);
        let Ok(Loaded::Workbook(fourth, _)) = load(&file) else {
            panic!("the file loads once more");
        };
        let chart = fourth.sheets[0].pictures[0].chart.clone().unwrap();
        assert_eq!(fourth.chart_data_text(&chart).unwrap(), text);
        let read =
            object::placement_rect(&fourth.sheets[0], &fourth.sheets[0].pictures[0].placement);
        assert!((read.y - placed.y).abs() < 0.01, "{read:?} {placed:?}");
        assert!(tab.save_changes_for_tests().drawings.is_empty());
    }

    const PNG_1X1: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\0\0\0\rIDATx\x9cc\xf8\xcf\xc0\xf0\x1f\0\x05\0\x01\xff\x89\x99=\x1d\0\0\0\0IEND\xaeB`\x82";

    /// Not a check of speed, a way to read it: `cargo test -- --nocapture`.
    #[test]
    fn moving_an_object_on_a_big_sheet_costs_no_cell_work() {
        let mut sheet = SheetBuilder::new("big", SheetKind::Worksheet);
        for row in 0..2000u32 {
            for col in 0..50u32 {
                sheet.push(row, Cell::new(col, Value::Number(f64::from(row + col))));
            }
        }
        let workbook = Workbook {
            sheets: vec![sheet.finish()],
            styles: vec![CellStyle::default()],
            ..Workbook::default()
        };
        let tokens = theme::Tokens::of(theme::ThemeMode::Light);
        let mut tab = SheetTab::new(workbook, Arc::new(Vec::new()), None, &tokens);
        tab.view.resize(900, 600, 1.0);
        with_picture(&mut tab);
        let started = std::time::Instant::now();
        for _ in 0..20 {
            tab.nudge_object(1.0, 0.0).unwrap();
        }
        let per = started.elapsed() / 20;
        let started = std::time::Instant::now();
        let _ = tab.save_changes_for_tests();
        println!(
            "100000 cells: a nudge {per:?}, save_changes {:?}",
            started.elapsed()
        );
        assert!(per < std::time::Duration::from_millis(250), "{per:?}");
    }

    /// A rule, a validation, a link, a picture and a chart on `tab`, which
    /// holds the scores of `s.csv` in A1:B4 (header, then 70, 40, 90).
    fn dress(tab: &mut SheetTab) {
        use aster_sheets::Validation;
        use aster_sheets::cond::{Compare, Kind};
        use aster_sheets::validation::{Allow, Operator};
        tab.view.resize(900, 600, 1.0);
        tab.view.select(CellRef::parse("B2").unwrap());
        tab.view.extend_to(CellRef::parse("B4").unwrap());
        let dxf = aster_sheets::cond_edit::Preset::ALL[0].dxf();
        tab.add_cond_rule(
            Kind::CellIs {
                op: Compare::Less,
                first: "60".into(),
                second: None,
            },
            Some(dxf),
        )
        .unwrap();
        assert!(tab.set_validation(Some(Validation {
            allow: Allow::Whole,
            operator: Operator::Between,
            first: "0".into(),
            second: "100".into(),
            ..Validation::default()
        })));
        tab.view.select(CellRef::parse("D1").unwrap());
        tab.set_link(&crate::office::cells::LinkEdit {
            address: String::new(),
            location: "A3".into(),
            display: "go".into(),
            tooltip: String::new(),
        })
        .unwrap();
        tab.view.select(CellRef::parse("A1").unwrap());
        tab.view.extend_to(CellRef::parse("B4").unwrap());
        tab.insert_chart(ChartKind::Column, "Chart").unwrap();
        tab.view.select(CellRef::parse("F8").unwrap());
        tab.insert_picture(Arc::from(PNG_1X1), (1, 1), "Picture")
            .unwrap();
        assert!(tab.view.set_zoom(150));
    }

    fn holds_all(book: &Workbook) {
        let sheet = &book.sheets[0];
        assert_eq!(sheet.cond_rule_count(), 1, "the conditional format");
        assert_eq!(sheet.validations.len(), 1, "the validation rule");
        assert_eq!(sheet.links().len(), 1, "the link");
        assert_eq!(sheet.pictures.len(), 2, "the chart and the picture");
        assert!(sheet.pictures.iter().any(|p| p.chart.is_some()));
        assert!(sheet.pictures.iter().any(|p| p.image.is_some()));
        assert_eq!(sheet.zoom, 150);
    }

    fn package_parts(bytes: &[u8]) -> (Vec<String>, Vec<String>) {
        let mut package = aster_ooxml::package::Package::open(bytes.to_vec()).unwrap();
        let names = package.part_names();
        let types = names
            .iter()
            .filter_map(|n| package.content_type(n).map(str::to_owned))
            .collect();
        let rels: Vec<String> = names
            .iter()
            .filter(|n| n.contains("worksheets/sheet"))
            .flat_map(|n| package.relationships(n).unwrap())
            .map(|r| r.kind)
            .collect();
        (types, rels)
    }

    #[test]
    fn a_table_saved_as_a_workbook_keeps_rules_links_pictures_charts_and_zoom() {
        use crate::office::{Loaded, load};
        let dir = tempfile::tempdir().unwrap();
        let csv = dir.path().join("s.csv");
        std::fs::write(&csv, "名称,分数\n甲,70\n乙,40\n丙,90\n").unwrap();
        let opened =
            crate::sheet_csv::read(&csv, crate::sheet_csv::Settings::default(), "en").unwrap();
        let tokens = theme::Tokens::of(theme::ThemeMode::Light);
        let mut tab = SheetTab::from_table(opened, csv, &tokens);
        dress(&mut tab);
        let out = dir.path().join("s.xlsx");
        let job = tab.begin_save_to(Some(&out)).unwrap();
        assert!(job.whole);
        // The recovery record is made by the same function.
        let record = tab.snapshot()().expect("the record is made");
        let record_path = dir.path().join("record.xlsx");
        std::fs::write(&record_path, &record).unwrap();
        let Ok(Loaded::Workbook(from_record, _)) = load(&record_path) else {
            panic!("the record loads");
        };
        holds_all(&from_record);
        let written = job.write(&out).unwrap();
        let Ok(Loaded::Workbook(again, _)) = load(&out) else {
            panic!("the saved workbook loads");
        };
        holds_all(&again);
        // The rule's look came along, not only its place.
        let rule = &again.sheets[0].cond_formats[0].rules[0];
        assert!(rule.dxf.is_some());
        // The package has the parts and relationships Excel looks for.
        let (types, rels) = package_parts(&written);
        for expected in [
            "application/vnd.openxmlformats-officedocument.drawing+xml",
            "application/vnd.openxmlformats-officedocument.drawingml.chart+xml",
            "image/png",
        ] {
            assert!(types.iter().any(|t| t == expected), "{expected}: {types:?}");
        }
        assert!(rels.iter().any(|k| k == "drawing"), "{rels:?}");
        let again_bytes = std::fs::read(&out).unwrap();
        let mut package = aster_ooxml::package::Package::open(again_bytes).unwrap();
        let name = package
            .part_names()
            .into_iter()
            .find(|n| {
                n.contains("worksheets/sheet")
                    && package
                        .relationships(n)
                        .unwrap()
                        .iter()
                        .any(|r| r.kind == "drawing")
            })
            .expect("a sheet with a drawing");
        let sheet_xml = String::from_utf8(package.read(&name).unwrap()).unwrap();
        assert!(sheet_xml.contains("<conditionalFormatting"), "{sheet_xml}");
        assert!(sheet_xml.contains("<dataValidations"));
        assert!(sheet_xml.contains("<hyperlinks"));
        assert!(sheet_xml.contains("<drawing "));
        assert!(sheet_xml.contains("zoomScale=\"150\""));
        let order = |tag: &str| sheet_xml.find(tag).unwrap_or_else(|| panic!("{tag}"));
        assert!(order("<sheetData") < order("<conditionalFormatting"));
        assert!(order("<conditionalFormatting") < order("<dataValidations"));
        assert!(order("<dataValidations") < order("<hyperlinks"));
        assert!(order("<hyperlinks") < order("<drawing "));
    }

    #[test]
    fn a_new_workbook_saves_rules_links_pictures_and_charts() {
        use crate::office::{Loaded, load};
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("new.xlsx");
        std::fs::write(&file, crate::office::blank_workbook("en")).unwrap();
        let Ok(Loaded::Workbook(workbook, source)) = load(&file) else {
            panic!("a blank workbook loads");
        };
        let tokens = theme::Tokens::of(theme::ThemeMode::Light);
        let mut tab = SheetTab::new(workbook, source, Some(file.clone()), &tokens);
        tab.type_cells(
            CellRef::parse("A1").unwrap(),
            &[
                vec!["名称".to_owned(), "分数".to_owned()],
                vec!["甲".to_owned(), "70".to_owned()],
                vec!["乙".to_owned(), "40".to_owned()],
                vec!["丙".to_owned(), "90".to_owned()],
            ],
            "en",
        );
        dress(&mut tab);
        let job = tab.begin_save().unwrap();
        let written = job.write(&file).unwrap();
        tab.finish_save(&job, &file, Some(written));
        let Ok(Loaded::Workbook(again, _)) = load(&file) else {
            panic!("the saved workbook loads");
        };
        holds_all(&again);
    }
}
