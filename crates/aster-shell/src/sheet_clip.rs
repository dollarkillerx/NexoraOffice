//! What a sheet tab does with the clipboard, links and cells: paste
//! special, the format painter, hyperlinks, inserting and deleting cells.
//! A child module of `office`, so it reaches the tab's history and marks.
//!
//! Each command is one undo step. What it changes beyond cells (links, list
//! rules, shifted cells) is kept in the step's `extra`; notes, merged areas
//! and sizes use the fields the step already has.

use aster_sheets::paste::{PasteOptions, PasteRefusal, PasteWhat, Pasted};
use aster_sheets::shift::{CellShift, ShiftRefusal};
use aster_sheets::validation::Validation;
use aster_sheets::{Clip, Hyperlink, LinkGoal};

use super::*;

/// What a step changed besides cells, notes, merged areas and sizes.
#[derive(Debug, Clone, Default)]
pub(super) struct Extra {
    /// A sheet's links: before, after.
    links: Vec<(usize, Vec<Hyperlink>, Vec<Hyperlink>)>,
    /// A sheet's list rules: before, after.
    rules: Vec<(usize, Vec<Validation>, Vec<Validation>)>,
    /// Cells inserted or deleted.
    shift: Option<Box<ShiftStep>>,
}

/// Cells inserted or deleted: the sheets before and after, and where
/// saving must look.
#[derive(Debug, Clone)]
struct ShiftStep {
    sheet: usize,
    shift: CellShift,
    before: Book,
    after: Book,
    /// Places on the sheet whose cell changed, and formulas elsewhere.
    places: Vec<CellRef>,
    formulas: Vec<(usize, CellRef)>,
}

/// The format painter waiting for a target: the formats it took, and
/// whether it stays on after one use (a double click).
#[derive(Debug, Clone)]
pub struct Painter {
    pub clip: Clip,
    pub sticky: bool,
    /// When it was picked up: a second press soon after makes it stay on.
    pub started: std::time::Instant,
}

/// How soon a second press of the painter button counts as a double click.
const DOUBLE: std::time::Duration = std::time::Duration::from_millis(500);

/// The zoom steps of a sheet, percent.
const ZOOM_STEPS: [u16; 14] = [
    10, 25, 50, 75, 90, 100, 110, 125, 150, 175, 200, 250, 300, 400,
];

/// The zoom one step up or down from `current` (`None`: back to 100).
pub fn sheet_zoom_step(current: u16, up: Option<bool>) -> u16 {
    match up {
        None => 100,
        Some(true) => ZOOM_STEPS
            .into_iter()
            .find(|&step| step > current)
            .unwrap_or(400),
        Some(false) => ZOOM_STEPS
            .into_iter()
            .rev()
            .find(|&step| step < current)
            .unwrap_or(10),
    }
}

/// What the link dialog hands back.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LinkEdit {
    /// A web, mail or file address; empty for a place in the workbook.
    pub address: String,
    /// A place in the workbook (`Sheet2!B3`); empty for an address.
    pub location: String,
    /// The text of the cell; empty keeps what the cell has (or takes the
    /// address when it has nothing).
    pub display: String,
    pub tooltip: String,
}

/// Why a link cannot be made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkRefusal {
    /// There is neither an address nor a place.
    Empty,
    /// The place is not a cell or range of the workbook.
    NoPlace,
    /// The cell holds a formula; its text would be lost.
    Formula,
}

/// The address as it is kept: a mail address and a web address typed
/// without their scheme get one.
pub fn normalized_address(text: &str) -> String {
    let text = text.trim();
    let has_scheme = text.split_once(':').is_some_and(|(s, _)| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
            && s.len() > 1
    });
    if has_scheme || text.is_empty() {
        return text.to_owned();
    }
    if text.contains('@') && !text.contains('/') && !text.contains(' ') {
        return format!("mailto:{text}");
    }
    if text.starts_with("www.") && !text.contains(' ') {
        return format!("https://{text}");
    }
    text.to_owned()
}

impl SheetTab {
    /// Whether the system clipboard's `text` is what was copied here.
    pub fn clip_matches(&self, text: &str) -> bool {
        let same = |a: &str, b: &str| a.replace('\r', "") == b.replace('\r', "");
        self.clip
            .as_ref()
            .is_some_and(|clip| same(&clip.text, text) && !text.is_empty())
    }

    /// Paste special at the selection. Cells copied here come with what
    /// the options choose; text from another program has only values (and
    /// their number formats), so any choice that has content pastes that.
    /// A cut is pasted as a copy would be. One undo step.
    pub fn paste_special(
        &mut self,
        text: &str,
        options: &PasteOptions,
        language: &str,
    ) -> Result<Vec<Change>, PasteRefusal> {
        if self.view.is_editing() {
            return Err(PasteRefusal::Nothing);
        }
        let sheet = self.view.sheet_index();
        let selection = self.view.selection();
        let mut options = *options;
        let clip = if self.clip_matches(text) {
            let mut clip = self.clip.clone().ok_or(PasteRefusal::Nothing)?;
            clip.cut = false;
            clip
        } else {
            if !options.what.has_content() {
                return Err(PasteRefusal::Nothing);
            }
            options.what = PasteWhat::ValuesAndNumberFormats;
            self.external_clip(text, language)
                .ok_or(PasteRefusal::Nothing)?
        };
        let styles_before = self.view.workbook().styles.len();
        let pasted = self
            .view
            .workbook_mut()
            .paste_special(&clip, sheet, selection, &options);
        let pasted = match pasted {
            Ok(pasted) => pasted,
            Err(refusal) => {
                self.drop_styles(styles_before);
                return Err(refusal);
            }
        };
        let range = pasted.range;
        let mut step = Step {
            styles_before,
            ..Step::default()
        };
        let mut changes = Vec::new();
        self.put_pasted(sheet, pasted, None, &mut step, &mut changes);
        if let Some(range) = range {
            self.view.select(range.first);
            self.view.extend_to(range.last);
        }
        self.finish_step(changes, step, styles_before)
    }

    /// The text of another program as cells of a clip, entered as typed.
    fn external_clip(&mut self, text: &str, language: &str) -> Option<Clip> {
        let rows = aster_sheets::parse_tsv(text);
        if rows.is_empty() {
            return None;
        }
        let sheet = self.view.sheet_index();
        let target = self.view.selection().first;
        let reading = self.reading(language);
        let mut cells = Vec::new();
        let mut width = 0u32;
        for (r, row) in rows.iter().enumerate() {
            width = width.max(u32::try_from(row.len()).unwrap_or(u32::MAX));
            for (c, field) in row.iter().enumerate() {
                let (Ok(r), Ok(c)) = (u32::try_from(r), u32::try_from(c)) else {
                    continue;
                };
                let at = CellRef::new(target.row.saturating_add(r), target.col.saturating_add(c));
                if at.row >= MAX_ROWS || at.col >= MAX_COLUMNS {
                    continue;
                }
                let (entry, look) = input::read(field, &reading);
                // Text that looks like a formula stays text.
                let entry = match entry {
                    input::Entry::Formula(_) => {
                        input::Entry::Value(aster_sheets::model::Value::Text(field.as_str().into()))
                    }
                    other => other,
                };
                if let Some(mut cell) = self.view.workbook_mut().entry_cell(sheet, at, entry, look)
                {
                    cell.col = c;
                    cells.push((CellRef::new(r, c), cell));
                }
            }
        }
        let height = u32::try_from(rows.len()).ok()?;
        Some(Clip {
            sheet,
            range: CellRange::new(
                CellRef::new(0, 0),
                CellRef::new(height - 1, width.max(1) - 1),
            ),
            cells,
            text: text.to_owned(),
            cut: false,
            comments: Vec::new(),
            rules: Vec::new(),
            links: Vec::new(),
            merges: Vec::new(),
            widths: Vec::new(),
        })
    }

    /// Put what a paste works out in place, adding to `step` and
    /// `changes`. Cells outside `only` are left out when it is given.
    fn put_pasted(
        &mut self,
        sheet: usize,
        pasted: Pasted,
        only: Option<CellRange>,
        step: &mut Step,
        changes: &mut Vec<Change>,
    ) {
        let inside = |at: CellRef| only.is_none_or(|r| r.contains(at));
        let cells: Vec<_> = pasted
            .cells
            .into_iter()
            .filter(|(at, _)| inside(*at))
            .collect();
        changes.extend(self.view.workbook_mut().set_cells(sheet, cells));
        for (at, after) in pasted.comments.into_iter().filter(|(at, _)| inside(*at)) {
            let before = self
                .view
                .workbook()
                .sheets
                .get(sheet)
                .and_then(|s| s.comments.get(&at).cloned());
            if before != after {
                self.put_comment(sheet, at, after.clone());
                step.comments.push((sheet, at, before, after));
            }
        }
        if let Some(after) = pasted.merges {
            let before = self.view.workbook().sheets[sheet].merges.clone();
            if before != after {
                self.set_merges(sheet, after.clone());
                step.merges.push((sheet, before, after));
            }
        }
        if let Some(after) = pasted.rules {
            let before = self.view.workbook().sheets[sheet].validations.clone();
            if before != after {
                self.put_rules(sheet, after.clone());
                step.extra
                    .get_or_insert_with(Box::default)
                    .rules
                    .push((sheet, before, after));
            }
        }
        if let Some(after) = pasted.links {
            let before = self.view.workbook().sheets[sheet].links().to_vec();
            if before != after {
                self.put_links(sheet, after.clone());
                step.extra
                    .get_or_insert_with(Box::default)
                    .links
                    .push((sheet, before, after));
            }
        }
        for (col, width) in pasted.widths {
            let before = self.view.workbook().sheets[sheet].columns.size(col);
            if (before - width).abs() > f64::EPSILON {
                self.set_size(sheet, Resize::Column(col), width);
                step.sizes.push((sheet, Resize::Column(col), before, width));
            }
        }
    }

    /// Note a finished step and push it; with nothing changed, the formats
    /// it made are dropped.
    fn finish_step(
        &mut self,
        changes: Vec<Change>,
        step: Step,
        styles_before: usize,
    ) -> Result<Vec<Change>, PasteRefusal> {
        let empty = changes.is_empty()
            && step.merges.is_empty()
            && step.sizes.is_empty()
            && step.comments.is_empty()
            && step.extra.is_none();
        if empty {
            self.drop_styles(styles_before);
            return Ok(changes);
        }
        self.note(&changes);
        self.refusal = None;
        let mut step = step;
        step.changes = changes.clone();
        self.history.push(step);
        Ok(changes)
    }

    fn put_links(&mut self, sheet: usize, links: Vec<Hyperlink>) {
        if let Some(target) = self.view.workbook_mut().sheets.get_mut(sheet) {
            target.set_links(links);
        }
        self.links_changed.insert(sheet);
    }

    fn put_rules(&mut self, sheet: usize, rules: Vec<Validation>) {
        if let Some(target) = self.view.workbook_mut().sheets.get_mut(sheet) {
            target.validations = rules;
        }
        self.rules_changed.insert(sheet);
    }

    // --- The format painter ---

    /// Take the formats of the selection. Returns whether there is
    /// something to paint with.
    pub fn paint_start(&mut self, sticky: bool) -> bool {
        if self.view.is_editing() {
            return false;
        }
        let Some(clip) =
            self.view
                .workbook()
                .copy(self.view.sheet_index(), self.view.selection(), false)
        else {
            return false;
        };
        self.painter = Some(Painter {
            clip,
            sticky,
            started: std::time::Instant::now(),
        });
        true
    }

    /// The painter button: picks the formats up, makes them stay on when
    /// pressed again at once (a double click), puts them down when pressed
    /// again later.
    pub fn paint_toggle(&mut self) -> bool {
        match &mut self.painter {
            Some(painter) if !painter.sticky && painter.started.elapsed() < DOUBLE => {
                painter.sticky = true;
                true
            }
            Some(_) => {
                self.painter = None;
                true
            }
            None => self.paint_start(false),
        }
    }

    /// Put the painter down (Esc, or the button again).
    pub fn paint_stop(&mut self) -> bool {
        self.painter.take().is_some()
    }

    /// Paint the formats on the selection: tiled over a larger one, once
    /// for a single use. One undo step. Nothing happens without a painter.
    ///
    /// Only formats are carried: conditional formatting and validation stay
    /// with the cells they are on, as a note or a link does.
    pub fn paint_apply(&mut self) -> Vec<Change> {
        let Some(painter) = self.painter.clone() else {
            return Vec::new();
        };
        if !painter.sticky {
            self.painter = None;
        }
        let sheet = self.view.sheet_index();
        let selection = self.view.selection();
        let (h, w) = (painter.clip.range.rows(), painter.clip.range.cols());
        let options = PasteOptions::formats();
        let styles_before = self.view.workbook().styles.len();
        let mut step = Step {
            styles_before,
            ..Step::default()
        };
        let mut changes = Vec::new();
        let whole = selection.rows() % h == 0 && selection.cols() % w == 0;
        let mut pasted_any = false;
        if whole || (selection.rows() <= h && selection.cols() <= w) {
            let at = if whole {
                selection
            } else {
                CellRange::single(selection.first)
            };
            match self
                .view
                .workbook_mut()
                .paste_special(&painter.clip, sheet, at, &options)
            {
                Ok(pasted) => {
                    self.put_pasted(sheet, pasted, None, &mut step, &mut changes);
                    pasted_any = true;
                }
                Err(_) => {
                    self.drop_styles(styles_before);
                }
            }
        } else {
            // A selection that is not a whole number of tiles: each tile
            // is put down whole and what falls outside is left out.
            let mut row = selection.first.row;
            'rows: while row <= selection.last.row {
                let mut col = selection.first.col;
                while col <= selection.last.col {
                    let origin = CellRange::single(CellRef::new(row, col));
                    if let Ok(mut pasted) = self.view.workbook_mut().paste_special(
                        &painter.clip,
                        sheet,
                        origin,
                        &options,
                    ) {
                        pasted.merges = None;
                        self.put_pasted(sheet, pasted, Some(selection), &mut step, &mut changes);
                        pasted_any = true;
                    } else {
                        break 'rows;
                    }
                    col = col.saturating_add(w);
                }
                row = row.saturating_add(h);
            }
        }
        if !pasted_any {
            self.drop_styles(styles_before);
            return Vec::new();
        }
        self.finish_step(changes, step, styles_before)
            .unwrap_or_default()
    }

    // --- Links ---

    /// The link of the active cell: its own or the one its `HYPERLINK`
    /// formula makes.
    pub fn active_link(&self) -> Option<Hyperlink> {
        self.view
            .workbook()
            .link_for(self.view.sheet_index(), self.view.selected())
    }

    /// Where the link at a cell goes, if it has one.
    pub fn link_goal(&self, at: CellRef) -> Option<(Hyperlink, LinkGoal)> {
        let link = self.view.workbook().link_for(self.view.sheet_index(), at)?;
        let goal = link.goal();
        Some((link, goal))
    }

    /// What the link dialog starts with: the active cell's link, or an
    /// empty one with the cell's text as its display.
    pub fn link_form(&self) -> LinkEdit {
        let text = self.view.selection_text().1;
        match self.active_link() {
            Some(link) => LinkEdit {
                address: link.address.clone().unwrap_or_default(),
                location: link.location.clone().unwrap_or_default(),
                display: if text.is_empty() {
                    link.display.clone().unwrap_or_default()
                } else {
                    text
                },
                tooltip: link.tooltip.clone().unwrap_or_default(),
            },
            None => LinkEdit {
                display: text,
                ..LinkEdit::default()
            },
        }
    }

    /// Put a link on the selection (the merged area when it is one cell),
    /// replacing links there. The text of the cell becomes `display` if
    /// that is given and different; with none the cell keeps its text or,
    /// being empty, takes the address. One undo step.
    pub fn set_link(&mut self, edit: &LinkEdit) -> Result<Vec<Change>, LinkRefusal> {
        let sheet = self.view.sheet_index();
        let address = normalized_address(&edit.address);
        let location = edit.location.trim().to_owned();
        if address.is_empty() && location.is_empty() {
            return Err(LinkRefusal::Empty);
        }
        if address.is_empty() && !self.place_exists(&location) {
            return Err(LinkRefusal::NoPlace);
        }
        self.view.cancel_edit();
        let selection = self.view.selection();
        let active = self.view.selected();
        let single = selection.first == selection.last
            || self
                .view
                .sheet()
                .and_then(|s| s.merge_at(active))
                .is_some_and(|m| *m == selection);
        let range = if single {
            self.view
                .sheet()
                .and_then(|s| s.merge_at(active).copied())
                .unwrap_or(CellRange::single(active))
        } else {
            selection
        };
        let existing = self.view.workbook().sheets[sheet]
            .cell(range.first)
            .cloned();
        if single && existing.as_ref().is_some_and(|c| c.formula.is_some()) {
            return Err(LinkRefusal::Formula);
        }
        let shown = if !edit.display.is_empty() {
            edit.display.clone()
        } else if !address.is_empty() {
            address.clone()
        } else {
            location.clone()
        };
        let before = self.view.workbook().sheets[sheet].links().to_vec();
        let mut links: Vec<Hyperlink> = before
            .iter()
            .filter(|l| !l.range.intersects(&range))
            .cloned()
            .collect();
        links.push(Hyperlink {
            range,
            address: (!address.is_empty()).then_some(address),
            location: (!location.is_empty()).then_some(location),
            display: (!edit.display.is_empty()).then(|| edit.display.clone()),
            tooltip: (!edit.tooltip.is_empty()).then(|| edit.tooltip.clone()),
        });
        let styles_before = self.view.workbook().styles.len();
        let mut changes = Vec::new();
        if single {
            let now = existing
                .as_ref()
                .map(|c| self.view.workbook().input_text(c))
                .unwrap_or_default();
            let wanted = if edit.display.is_empty() {
                (now.is_empty()).then_some(shown)
            } else {
                (edit.display != now).then(|| edit.display.clone())
            };
            if let Some(text) = wanted {
                let style = existing.as_ref().map_or(0, |c| c.style);
                let cell = aster_sheets::Cell {
                    col: range.first.col,
                    value: aster_sheets::model::Value::Text(text.as_str().into()),
                    style,
                    formula: None,
                };
                changes = self
                    .view
                    .workbook_mut()
                    .set_cells(sheet, vec![(range.first, Some(cell))]);
            }
        }
        self.put_links(sheet, links.clone());
        let step = Step {
            styles_before,
            extra: Some(Box::new(Extra {
                links: vec![(sheet, before, links)],
                ..Extra::default()
            })),
            ..Step::default()
        };
        self.finish_step(changes, step, styles_before)
            .map_err(|_| LinkRefusal::Empty)
    }

    /// Whether `place` (`Sheet2!B3`, or a cell of this sheet) is a range of
    /// the workbook.
    fn place_exists(&self, place: &str) -> bool {
        match aster_sheets::validation::parse_range(place) {
            Some((None, _)) => true,
            Some((Some(name), _)) => self
                .view
                .workbook()
                .sheets
                .iter()
                .any(|s| s.name.eq_ignore_ascii_case(&name)),
            None => false,
        }
    }

    /// Take the links off the selection, keeping the text. One undo step.
    pub fn remove_link(&mut self) -> bool {
        let sheet = self.view.sheet_index();
        let selection = self.view.selection();
        let before = self.view.workbook().sheets[sheet].links().to_vec();
        let merged = self
            .view
            .sheet()
            .and_then(|s| s.merge_at(self.view.selected()).copied());
        let area = merged.map_or(selection, |m| selection.union(&m));
        let links: Vec<Hyperlink> = before
            .iter()
            .filter(|l| !l.range.intersects(&area))
            .cloned()
            .collect();
        // A cell whose link is a `HYPERLINK` formula keeps it: that is its
        // content, not a link of its own.
        if links.len() == before.len() {
            return false;
        }
        self.put_links(sheet, links.clone());
        self.history.push(Step {
            styles_before: self.view.workbook().styles.len(),
            extra: Some(Box::new(Extra {
                links: vec![(sheet, before, links)],
                ..Extra::default()
            })),
            ..Step::default()
        });
        self.refusal = None;
        true
    }

    // --- Inserting and deleting cells ---

    /// Insert or delete the cells of the selection, moving the ones after
    /// them along `columns` (right or left) or down or up. Formulas, names,
    /// rules, notes, merged areas, links, the filter and the print area
    /// follow. One undo step.
    pub fn change_cells(&mut self, columns: bool, insert: bool) -> Result<(), Refusal> {
        let sheet = self.view.sheet_index();
        let range = self.view.selection();
        let shift = CellShift::new(range, columns, insert);
        match self.view.workbook().shift_refusal(sheet, &shift) {
            Some(ShiftRefusal::Holds(what)) => return Err(Refusal::Holds(what)),
            Some(ShiftRefusal::Full) => return Err(Refusal::Full),
            Some(ShiftRefusal::Merged) => return Err(Refusal::CellsMerged),
            Some(ShiftRefusal::Filter) => return Err(Refusal::CellsFilter),
            None => {}
        }
        self.view.cancel_edit();
        let before = self.book();
        let done = self.view.workbook_mut().shift_cells(sheet, &shift);
        let after = self.book();
        let step = ShiftStep {
            sheet,
            shift,
            before,
            after,
            places: done.places,
            formulas: done.formulas,
        };
        self.mark_shift(&step, false);
        self.history.push(Step {
            styles_before: self.view.workbook().styles.len(),
            extra: Some(Box::new(Extra {
                shift: Some(Box::new(step)),
                ..Extra::default()
            })),
            ..Step::default()
        });
        self.refusal = None;
        self.reload_calc();
        Ok(())
    }

    /// Note what saving must write after cells moved (`undone`: they moved
    /// back).
    fn mark_shift(&mut self, step: &ShiftStep, undone: bool) {
        let sheet = step.sheet;
        let (moving, record) = if undone {
            (step.shift.inverse(), step.shift)
        } else {
            (step.shift, step.shift)
        };
        // What was already to be written moves with its cells.
        let remap = |set: &mut BTreeSet<(usize, CellRef)>| {
            *set = std::mem::take(set)
                .into_iter()
                .filter_map(|(s, at)| {
                    if s == sheet {
                        Some((s, moving.moved(at)?))
                    } else {
                        Some((s, at))
                    }
                })
                .collect();
        };
        remap(&mut self.dirty);
        remap(&mut self.edited);
        for &at in &step.places {
            self.dirty.insert((sheet, at));
            self.edited.insert((sheet, at));
        }
        for &cell in &step.formulas {
            self.dirty.insert(cell);
            self.edited.insert(cell);
        }
        self.formulas_changed = true;
        for set in [
            &mut self.merges_changed,
            &mut self.comments_changed,
            &mut self.filter_changed,
            &mut self.print_areas_changed,
            &mut self.links_changed,
            &mut self.rules_changed,
        ] {
            set.insert(sheet);
        }
        if let Some(Some(file)) = self.origins.get(sheet).copied() {
            let at = self.structure.len();
            // Undoing the last shift still to be saved takes it out.
            let undone_last =
                undone && !self.saving && self.shifted.last() == Some(&(file, at, record));
            if undone_last {
                self.shifted.pop();
            } else {
                self.shifted.push((file, at, moving));
            }
        }
    }

    pub(super) fn undo_extra(&mut self, step: &Step) {
        let Some(extra) = &step.extra else {
            return;
        };
        for (sheet, before, _) in extra.links.iter().rev() {
            self.put_links(*sheet, before.clone());
        }
        for (sheet, before, _) in extra.rules.iter().rev() {
            self.put_rules(*sheet, before.clone());
        }
        if let Some(shift) = &extra.shift {
            self.put_book(&shift.before);
            self.mark_shift(shift, true);
            self.reload_calc();
        }
    }

    pub(super) fn redo_extra(&mut self, step: &Step) {
        let Some(extra) = &step.extra else {
            return;
        };
        for (sheet, _, after) in &extra.links {
            self.put_links(*sheet, after.clone());
        }
        for (sheet, _, after) in &extra.rules {
            self.put_rules(*sheet, after.clone());
        }
        if let Some(shift) = &extra.shift {
            self.put_book(&shift.after);
            self.mark_shift(shift, false);
            self.reload_calc();
        }
    }
}
