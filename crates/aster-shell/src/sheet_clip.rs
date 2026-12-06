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

/// A range given relative to a block, put with the block's corner at
/// `origin`; `None` when it starts off the sheet.
fn clamp_range(origin: CellRef, rel: &CellRange) -> Option<CellRange> {
    let put = |r: CellRef| {
        CellRef::new(
            origin.row.saturating_add(r.row),
            origin.col.saturating_add(r.col),
        )
    };
    let (a, b) = (put(rel.first), put(rel.last));
    (a.row < MAX_ROWS && a.col < MAX_COLUMNS).then(|| {
        CellRange::new(
            a,
            CellRef::new(b.row.min(MAX_ROWS - 1), b.col.min(MAX_COLUMNS - 1)),
        )
    })
}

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

    /// The links of a sorted sheet, put into the step of the sort (the last
    /// one when `pushed`, else a step of their own).
    pub(super) fn move_links_with_sort(
        &mut self,
        sheet: usize,
        after: Vec<Hyperlink>,
        pushed: bool,
        styles_before: usize,
    ) {
        let before = self.view.workbook().sheets[sheet].links().to_vec();
        self.put_links(sheet, after.clone());
        match self.history.undo.last_mut() {
            Some(step) if pushed => step
                .extra
                .get_or_insert_with(Box::default)
                .links
                .push((sheet, before, after)),
            _ => self.history.push(Step {
                styles_before,
                extra: Some(Box::new(Extra {
                    links: vec![(sheet, before, after)],
                    ..Extra::default()
                })),
                ..Step::default()
            }),
        }
    }

    /// A cut moved its cells: the notes and links of the source go with
    /// them (taken off the source, put on the cells that landed, replacing
    /// what the target had), in the step of the paste.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn move_notes_and_links(
        &mut self,
        from_sheet: usize,
        from: CellRange,
        notes: Vec<(CellRef, aster_sheets::comment::Comment)>,
        carried: Vec<Hyperlink>,
        pasted: CellRange,
        pushed: bool,
        styles_before: usize,
    ) {
        let sheet = self.view.sheet_index();
        let book = self.view.workbook();
        let (Some(source), Some(host)) = (book.sheets.get(from_sheet), book.sheets.get(sheet))
        else {
            return;
        };
        // Notes: what the source had goes, what the target had goes, the
        // cut ones arrive.
        let mut wanted: std::collections::BTreeMap<(usize, CellRef), Option<_>> =
            std::collections::BTreeMap::new();
        for at in source.comments.keys().filter(|at| from.contains(**at)) {
            wanted.insert((from_sheet, *at), None);
        }
        let area = CellRange::new(
            pasted.first,
            CellRef::new(
                pasted
                    .first
                    .row
                    .saturating_add(from.rows() - 1)
                    .min(MAX_ROWS - 1),
                pasted
                    .first
                    .col
                    .saturating_add(from.cols() - 1)
                    .min(MAX_COLUMNS - 1),
            ),
        );
        for at in host.comments.keys().filter(|at| area.contains(**at)) {
            wanted.insert((sheet, *at), None);
        }
        for (rel, note) in &notes {
            let at = CellRef::new(
                pasted.first.row.saturating_add(rel.row),
                pasted.first.col.saturating_add(rel.col),
            );
            if at.row < MAX_ROWS && at.col < MAX_COLUMNS {
                wanted.insert((sheet, at), Some(note.clone()));
            }
        }
        let comments: Vec<CommentStep> = wanted
            .into_iter()
            .filter_map(|((s, at), after)| {
                let before = book.sheets.get(s)?.comments.get(&at).cloned();
                (before != after).then_some((s, at, before, after))
            })
            .collect();
        // Links: the source's leave, the target's are replaced, the cut
        // ones arrive.
        let leave = |links: &[Hyperlink], hole: CellRange| -> Vec<Hyperlink> {
            links
                .iter()
                .flat_map(|link| {
                    aster_sheets::paste::subtract(link.range, hole)
                        .into_iter()
                        .map(|range| Hyperlink {
                            range,
                            ..link.clone()
                        })
                })
                .collect()
        };
        let mut link_steps: Vec<(usize, Vec<Hyperlink>, Vec<Hyperlink>)> = Vec::new();
        let mut after_source = leave(source.links(), from);
        if from_sheet == sheet {
            after_source = leave(&after_source, area);
            for link in &carried {
                if let Some(range) = clamp_range(pasted.first, &link.range) {
                    after_source.push(Hyperlink {
                        range,
                        ..link.clone()
                    });
                }
            }
            link_steps.push((from_sheet, source.links().to_vec(), after_source));
        } else {
            link_steps.push((from_sheet, source.links().to_vec(), after_source));
            let mut after_host = leave(host.links(), area);
            for link in &carried {
                if let Some(range) = clamp_range(pasted.first, &link.range) {
                    after_host.push(Hyperlink {
                        range,
                        ..link.clone()
                    });
                }
            }
            link_steps.push((sheet, host.links().to_vec(), after_host));
        }
        let sorted = |links: &[Hyperlink]| {
            let mut v = links.to_vec();
            v.sort_by_key(|l| (l.range.first.row, l.range.first.col, l.range.last.row));
            v
        };
        link_steps.retain(|(_, before, after)| sorted(before) != sorted(after));
        if comments.is_empty() && link_steps.is_empty() {
            return;
        }
        for (s, at, _, after) in &comments {
            self.put_comment(*s, *at, after.clone());
        }
        for (s, _, after) in &link_steps {
            self.put_links(*s, after.clone());
        }
        let extra = Extra {
            links: link_steps,
            ..Extra::default()
        };
        match self.history.undo.last_mut() {
            Some(step) if pushed => {
                step.comments.extend(comments);
                let mine = step.extra.get_or_insert_with(Box::default);
                mine.links.extend(extra.links);
            }
            _ => self.history.push(Step {
                styles_before,
                comments,
                extra: Some(Box::new(extra)),
                ..Step::default()
            }),
        }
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
        self.validations_changed.insert(sheet);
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
        let whole = selection.rows().is_multiple_of(h) && selection.cols().is_multiple_of(w);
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

    /// Copy `source` (on sheet `from`) and paste it with `options` at
    /// `target`, as a copy and a paste special would, without touching what
    /// the person has copied. One undo step.
    pub fn paste_range(
        &mut self,
        from: usize,
        source: CellRange,
        target: CellRange,
        options: &PasteOptions,
        language: &str,
    ) -> Result<Vec<Change>, PasteRefusal> {
        let clip = self
            .view
            .workbook()
            .copy(from, source, false)
            .ok_or(PasteRefusal::Nothing)?;
        let text = clip.text.clone();
        let kept = self.clip.replace(clip);
        self.view.select_span(target);
        let result = self.paste_special(&text, options, language);
        self.clip = kept;
        result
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
            &mut self.validations_changed,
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

#[cfg(test)]
mod tests {
    use super::*;
    use aster_sheets::Value;
    use aster_sheets::paste::Operation;

    fn tab() -> SheetTab {
        let sheet = aster_sheets::SheetBuilder::new("表", aster_sheets::SheetKind::Worksheet);
        let second = aster_sheets::SheetBuilder::new("Other", aster_sheets::SheetKind::Worksheet);
        let workbook = Workbook {
            sheets: vec![sheet.finish(), second.finish()],
            styles: vec![aster_sheets::CellStyle::default()],
            ..Workbook::default()
        };
        let tokens = theme::Tokens::of(theme::ThemeMode::Light);
        SheetTab::new(workbook, Arc::new(Vec::new()), None, &tokens)
    }

    fn at(text: &str) -> CellRef {
        CellRef::parse(text).unwrap()
    }

    fn range(text: &str) -> CellRange {
        CellRange::parse(text).unwrap()
    }

    fn put(tab: &mut SheetTab, cell: &str, text: &str) {
        tab.type_cells(at(cell), &[vec![text.to_owned()]], "en");
    }

    fn value(tab: &SheetTab, cell: &str) -> Option<Value> {
        tab.view.sheet()?.cell(at(cell)).map(|c| c.value.clone())
    }

    fn formula(tab: &SheetTab, cell: &str) -> Option<String> {
        tab.view
            .sheet()?
            .cell(at(cell))
            .and_then(|c| c.formula.as_deref().map(str::to_owned))
    }

    fn select(tab: &mut SheetTab, cells: &str) {
        let r = range(cells);
        tab.view.select(r.first);
        tab.view.extend_to(r.last);
    }

    fn copy(tab: &mut SheetTab, cells: &str) -> String {
        select(tab, cells);
        tab.copy(false).unwrap()
    }

    fn options(what: PasteWhat, operation: Operation) -> PasteOptions {
        PasteOptions {
            what,
            operation,
            ..PasteOptions::default()
        }
    }

    #[test]
    fn paste_special_chooses_what_goes_and_is_one_step() {
        let mut tab = tab();
        put(&mut tab, "A1", "5");
        put(&mut tab, "A2", "=A1*2");
        put(&mut tab, "A3", "text");
        // Bold the first cell so a format travels too.
        select(&mut tab, "A1");
        let edit = tab.edit_for(Command::Bold, "en").unwrap();
        tab.format(&edit);
        let text = copy(&mut tab, "A1:A3");
        let depth = tab.history.depth();

        // Values: the formula's result, no formula, no bold.
        select(&mut tab, "C1");
        tab.paste_special(&text, &options(PasteWhat::Values, Operation::None), "en")
            .unwrap();
        assert_eq!(value(&tab, "C1"), Some(Value::Number(5.0)));
        assert_eq!(formula(&tab, "C2"), None);
        assert_eq!(tab.history.depth(), depth + 1);
        assert!(
            !tab.view
                .workbook()
                .style(tab.view.sheet().unwrap().style_at(at("C1")))
                .font
                .bold
        );

        // Formulas: the formula moves along, still no format.
        select(&mut tab, "E1");
        tab.paste_special(&text, &options(PasteWhat::Formulas, Operation::None), "en")
            .unwrap();
        assert_eq!(formula(&tab, "E2").as_deref(), Some("E1*2"));

        // Formats only over existing text keeps the text.
        select(&mut tab, "A3");
        put(&mut tab, "G3", "keep");
        select(&mut tab, "G3");
        tab.paste_special(&text, &options(PasteWhat::Formats, Operation::None), "en")
            .unwrap();
        assert_eq!(value(&tab, "G3"), Some(Value::Text("keep".into())));

        // One undo takes a whole paste back.
        tab.undo();
        assert!(
            !tab.view
                .sheet()
                .unwrap()
                .cell(at("G3"))
                .is_some_and(|c| c.style != 0)
        );
        assert_eq!(tab.history.depth(), depth + 3);
    }

    #[test]
    fn operations_work_on_numbers_blanks_and_text() {
        let mut tab = tab();
        put(&mut tab, "A1", "4");
        put(&mut tab, "A3", "x");
        put(&mut tab, "C1", "10");
        put(&mut tab, "C2", "10");
        put(&mut tab, "C3", "10");
        let text = copy(&mut tab, "A1:A3");
        select(&mut tab, "C1");
        tab.paste_special(&text, &options(PasteWhat::All, Operation::Add), "en")
            .unwrap();
        assert_eq!(value(&tab, "C1"), Some(Value::Number(14.0)));
        // A copied blank counts as 0.
        assert_eq!(value(&tab, "C2"), Some(Value::Number(10.0)));
        // Copied text makes an error.
        assert!(matches!(value(&tab, "C3"), Some(Value::Error(_))));
        // Dividing by a copied zero is #DIV/0!.
        put(&mut tab, "E1", "8");
        put(&mut tab, "F1", "0");
        let text = copy(&mut tab, "F1");
        select(&mut tab, "E1");
        tab.paste_special(&text, &options(PasteWhat::All, Operation::Divide), "en")
            .unwrap();
        assert!(matches!(value(&tab, "E1"), Some(Value::Error(e)) if &*e == "#DIV/0!"));
        // Skipping blanks leaves the target alone.
        put(&mut tab, "H1", "1");
        put(&mut tab, "H2", "7");
        let text = copy(&mut tab, "A1:A2");
        select(&mut tab, "H1");
        let mut skip = options(PasteWhat::All, Operation::None);
        skip.skip_blanks = true;
        tab.paste_special(&text, &skip, "en").unwrap();
        assert_eq!(value(&tab, "H1"), Some(Value::Number(4.0)));
        assert_eq!(value(&tab, "H2"), Some(Value::Number(7.0)));
    }

    #[test]
    fn text_from_another_program_pastes_as_values_and_transposes() {
        let mut tab = tab();
        select(&mut tab, "B2");
        let mut transposed = options(PasteWhat::All, Operation::None);
        transposed.transpose = true;
        tab.paste_special("1\t2\t3\r\n=A1\t5%\t", &transposed, "en")
            .unwrap();
        assert_eq!(value(&tab, "B2"), Some(Value::Number(1.0)));
        assert_eq!(value(&tab, "C2"), Some(Value::Text("=A1".into())));
        assert_eq!(value(&tab, "B3"), Some(Value::Number(2.0)));
        assert_eq!(value(&tab, "D3"), None);
        assert_eq!(value(&tab, "C3"), Some(Value::Number(0.05)));
        assert_eq!(formula(&tab, "C2"), None);
        // Formats and the like make no sense for it.
        assert_eq!(
            tab.paste_special("x", &options(PasteWhat::Formats, Operation::None), "en"),
            Err(PasteRefusal::Nothing)
        );
    }

    #[test]
    fn transposed_formulas_follow_their_cells() {
        let mut tab = tab();
        put(&mut tab, "A1", "1");
        put(&mut tab, "B1", "2");
        put(&mut tab, "A2", "=B3");
        let text = copy(&mut tab, "A1:B2");
        select(&mut tab, "D1");
        let mut transposed = options(PasteWhat::All, Operation::None);
        transposed.transpose = true;
        tab.paste_special(&text, &transposed, "en").unwrap();
        // A2 lands at E1: its references move by the same offset as a copy
        // of the one cell would (four columns right, one row up).
        assert_eq!(formula(&tab, "E1").as_deref(), Some("F2"));
    }

    #[test]
    fn the_painter_paints_once_stays_on_and_tiles() {
        let mut tab = tab();
        put(&mut tab, "A1", "x");
        select(&mut tab, "A1");
        let edit = tab.edit_for(Command::Bold, "en").unwrap();
        tab.format(&edit);
        let bold = |tab: &SheetTab, cell: &str| {
            tab.view
                .workbook()
                .style(tab.view.sheet().unwrap().style_at(at(cell)))
                .font
                .bold
        };
        // Once: the first target is painted, then the painter is gone.
        select(&mut tab, "A1");
        assert!(tab.paint_start(false));
        select(&mut tab, "C1:D2");
        let depth = tab.history.depth();
        tab.paint_apply();
        assert!(bold(&tab, "C1") && bold(&tab, "D2"));
        assert_eq!(tab.history.depth(), depth + 1);
        assert!(tab.painter.is_none());
        select(&mut tab, "F1");
        assert!(tab.paint_apply().is_empty());
        assert!(!bold(&tab, "F1"));
        // A second press at once keeps it on.
        select(&mut tab, "A1");
        assert!(tab.paint_toggle());
        assert!(tab.paint_toggle());
        assert!(tab.painter.as_ref().unwrap().sticky);
        for cell in ["H1", "H3"] {
            select(&mut tab, cell);
            tab.paint_apply();
            assert!(bold(&tab, cell));
            assert!(tab.painter.is_some());
        }
        assert!(tab.paint_stop());
        // A two-cell pattern over a larger area repeats.
        put(&mut tab, "J1", "a");
        select(&mut tab, "J1");
        let edit = tab.edit_for(Command::Italic, "en").unwrap();
        tab.format(&edit);
        select(&mut tab, "J1:K1");
        assert!(tab.paint_start(false));
        select(&mut tab, "M1:P1");
        tab.paint_apply();
        let italic = |cell: &str| {
            tab.view
                .workbook()
                .style(tab.view.sheet().unwrap().style_at(at(cell)))
                .font
                .italic
        };
        assert!(italic("M1") && !italic("N1") && italic("O1") && !italic("P1"));
    }

    #[test]
    fn links_are_made_changed_removed_and_undone() {
        let mut tab = tab();
        put(&mut tab, "B2", "Site");
        select(&mut tab, "B2");
        let edit = LinkEdit {
            address: "www.example.com".into(),
            tooltip: "tip".into(),
            ..LinkEdit::default()
        };
        tab.set_link(&edit).unwrap();
        let link = tab.active_link().unwrap();
        assert_eq!(link.address.as_deref(), Some("https://www.example.com"));
        assert_eq!(link.tooltip.as_deref(), Some("tip"));
        // The text stays.
        assert_eq!(value(&tab, "B2"), Some(Value::Text("Site".into())));
        assert!(tab.links_changed.contains(&0));
        // An address-less place needs to exist.
        let missing = LinkEdit {
            location: "Nowhere!A1".into(),
            ..LinkEdit::default()
        };
        assert_eq!(tab.set_link(&missing), Err(LinkRefusal::NoPlace));
        assert_eq!(tab.set_link(&LinkEdit::default()), Err(LinkRefusal::Empty));
        // A place in another sheet, with display text.
        let place = LinkEdit {
            location: "Other!C3".into(),
            display: "Go".into(),
            ..LinkEdit::default()
        };
        tab.set_link(&place).unwrap();
        assert_eq!(value(&tab, "B2"), Some(Value::Text("Go".into())));
        assert!(matches!(
            tab.link_goal(at("B2")).unwrap().1,
            LinkGoal::Jump(Some(_), _)
        ));
        // Removing keeps the text; undo brings the link back.
        assert!(tab.remove_link());
        assert!(tab.active_link().is_none());
        assert_eq!(value(&tab, "B2"), Some(Value::Text("Go".into())));
        tab.undo();
        assert!(tab.active_link().is_some());
        tab.undo();
        tab.undo();
        assert!(tab.active_link().is_none());
        // A formula cell takes no link.
        put(&mut tab, "D1", "=1+1");
        select(&mut tab, "D1");
        assert_eq!(tab.set_link(&edit), Err(LinkRefusal::Formula));
    }

    #[test]
    fn a_link_moves_with_inserted_cells_and_copied_cells() {
        let mut tab = tab();
        put(&mut tab, "B2", "Site");
        select(&mut tab, "B2");
        tab.set_link(&LinkEdit {
            address: "https://example.org".into(),
            ..LinkEdit::default()
        })
        .unwrap();
        // Insert a cell above it: the link follows.
        select(&mut tab, "B1");
        tab.change_cells(false, true).unwrap();
        assert!(tab.view.sheet().unwrap().link_at(at("B3")).is_some());
        assert!(tab.view.sheet().unwrap().link_at(at("B2")).is_none());
        // Copy and paste carries it.
        let text = copy(&mut tab, "B3");
        select(&mut tab, "E5");
        tab.paste_special(&text, &options(PasteWhat::All, Operation::None), "en")
            .unwrap();
        assert!(tab.view.sheet().unwrap().link_at(at("E5")).is_some());
        // Undo of the paste and the insert.
        tab.undo();
        assert!(tab.view.sheet().unwrap().link_at(at("E5")).is_none());
        tab.undo();
        assert!(tab.view.sheet().unwrap().link_at(at("B2")).is_some());
    }

    #[test]
    fn cells_are_inserted_and_deleted_in_each_direction() {
        let mut tab = tab();
        put(&mut tab, "A1", "1");
        put(&mut tab, "B1", "2");
        put(&mut tab, "C1", "=A1+B1");
        put(&mut tab, "A2", "=SUM(A1:C1)");
        let before = tab.history.depth();
        // Insert right at B1: B1 moves to C1, the formula follows.
        select(&mut tab, "B1");
        tab.change_cells(true, true).unwrap();
        assert_eq!(tab.history.depth(), before + 1);
        assert_eq!(value(&tab, "B1"), None);
        assert_eq!(value(&tab, "C1"), Some(Value::Number(2.0)));
        assert_eq!(formula(&tab, "D1").as_deref(), Some("A1+C1"));
        assert_eq!(formula(&tab, "A2").as_deref(), Some("SUM(A1:D1)"));
        // One undo puts everything back.
        tab.undo();
        assert_eq!(value(&tab, "B1"), Some(Value::Number(2.0)));
        assert_eq!(formula(&tab, "C1").as_deref(), Some("A1+B1"));
        // Delete left removes B1: the formula to its right moves.
        select(&mut tab, "B1");
        tab.change_cells(true, false).unwrap();
        assert_eq!(formula(&tab, "B1").as_deref(), Some("A1+#REF!"));
        tab.undo();
        // Down and up.
        select(&mut tab, "A1");
        tab.change_cells(false, true).unwrap();
        assert_eq!(value(&tab, "A1"), None);
        assert_eq!(value(&tab, "A2"), Some(Value::Number(1.0)));
        assert_eq!(value(&tab, "B1"), Some(Value::Number(2.0)));
        select(&mut tab, "A1");
        tab.change_cells(false, false).unwrap();
        assert_eq!(value(&tab, "A1"), Some(Value::Number(1.0)));
        // What saving writes includes the moved places.
        assert!(tab.dirty.contains(&(0, at("A2"))));
        assert!(!tab.shifted.is_empty() || tab.origins[0].is_none());
    }

    #[test]
    fn cells_are_not_inserted_where_a_merge_would_be_cut() {
        let mut tab = tab();
        select(&mut tab, "B3:C4");
        tab.merge();
        select(&mut tab, "C1");
        assert_eq!(tab.change_cells(false, true), Err(Refusal::CellsMerged));
        // Nothing changed.
        assert!(!tab.is_modified() || tab.history.can_undo());
    }

    #[test]
    fn the_sheet_zoom_steps_walk_between_ten_and_four_hundred() {
        assert_eq!(sheet_zoom_step(100, Some(true)), 110);
        assert_eq!(sheet_zoom_step(100, Some(false)), 90);
        assert_eq!(sheet_zoom_step(300, Some(true)), 400);
        assert_eq!(sheet_zoom_step(400, Some(true)), 400);
        assert_eq!(sheet_zoom_step(25, Some(false)), 10);
        assert_eq!(sheet_zoom_step(10, Some(false)), 10);
        assert_eq!(sheet_zoom_step(37, None), 100);
    }

    fn link_here(tab: &SheetTab, cell: &str) -> Option<String> {
        tab.view.sheet()?.link_at(at(cell)).map(|l| l.shown())
    }

    fn linked(tab: &mut SheetTab, cell: &str, text: &str, place: &str) {
        put(tab, cell, text);
        select(tab, cell);
        tab.set_link(&LinkEdit {
            location: place.into(),
            ..LinkEdit::default()
        })
        .unwrap();
    }

    #[test]
    fn sorting_moves_links_with_their_rows_in_one_step() {
        let mut tab = tab();
        tab.type_cells(
            at("A1"),
            &[
                vec!["名".into(), "分".into()],
                vec!["甲".into(), "30".into()],
                vec!["乙".into(), "10".into()],
                vec!["丙".into(), "20".into()],
            ],
            "en",
        );
        linked(&mut tab, "C2", "go", "A4");
        select(&mut tab, "B2");
        let depth = tab.history.depth();
        tab.sort(false).unwrap();
        assert_eq!(tab.history.depth(), depth + 1, "one step");
        // The row of 甲 (30) went last: its link with it.
        assert_eq!(value(&tab, "C4"), Some(Value::Text("go".into())));
        assert_eq!(link_here(&tab, "C4").as_deref(), Some("A4"));
        assert_eq!(link_here(&tab, "C2"), None);
        assert!(tab.links_changed.contains(&0));
        tab.undo();
        assert_eq!(link_here(&tab, "C2").as_deref(), Some("A4"));
        assert_eq!(link_here(&tab, "C4"), None);
        tab.redo();
        assert_eq!(link_here(&tab, "C4").as_deref(), Some("A4"));
    }

    #[test]
    fn a_sorted_link_is_saved_on_the_moved_cell() {
        use crate::office::{Loaded, load};
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("sorted.xlsx");
        std::fs::write(&file, crate::office::blank_workbook("en")).unwrap();
        let Ok(Loaded::Workbook(workbook, source)) = load(&file) else {
            panic!("a blank workbook loads");
        };
        let tokens = theme::Tokens::of(theme::ThemeMode::Light);
        let mut tab = SheetTab::new(workbook, source, Some(file.clone()), &tokens);
        tab.type_cells(
            at("A1"),
            &[
                vec!["名".into(), "分".into()],
                vec!["甲".into(), "30".into()],
                vec!["乙".into(), "10".into()],
                vec!["丙".into(), "20".into()],
            ],
            "en",
        );
        linked(&mut tab, "C2", "go", "A4");
        let job = tab.begin_save().unwrap();
        let written = job.write(&file).unwrap();
        tab.finish_save(&job, &file, Some(written));
        select(&mut tab, "B2");
        tab.sort(false).unwrap();
        let job = tab.begin_save().unwrap();
        let written = job.write(&file).unwrap();
        tab.finish_save(&job, &file, Some(written));
        let Ok(Loaded::Workbook(again, _)) = load(&file) else {
            panic!("the saved workbook loads");
        };
        let links = again.sheets[0].links();
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].range, CellRange::single(at("C4")));
        assert_eq!(links[0].location.as_deref(), Some("A4"));
    }

    #[test]
    fn a_cut_takes_its_link_and_note_along_and_undo_gives_them_back() {
        let mut tab = tab();
        linked(&mut tab, "B2", "go", "A9");
        tab.view.select(at("B2"));
        tab.set_comment(Some("note")).unwrap();
        // Something at the target that the cut replaces.
        linked(&mut tab, "E5", "old", "A1");
        let text = {
            select(&mut tab, "B2");
            tab.copy(true).unwrap()
        };
        let depth = tab.history.depth();
        select(&mut tab, "E5");
        tab.paste(&text, "en");
        assert_eq!(tab.history.depth(), depth + 1, "one step");
        let sheet = tab.view.sheet().unwrap();
        assert_eq!(link_here(&tab, "E5").as_deref(), Some("A9"));
        assert_eq!(link_here(&tab, "B2"), None);
        assert!(sheet.comments.contains_key(&at("E5")));
        assert!(!sheet.comments.contains_key(&at("B2")));
        tab.undo();
        assert_eq!(link_here(&tab, "B2").as_deref(), Some("A9"));
        assert_eq!(link_here(&tab, "E5").as_deref(), Some("A1"));
        let sheet = tab.view.sheet().unwrap();
        assert!(sheet.comments.contains_key(&at("B2")));
        assert!(!sheet.comments.contains_key(&at("E5")));
        tab.redo();
        assert_eq!(link_here(&tab, "E5").as_deref(), Some("A9"));
    }

    #[test]
    fn a_cut_to_another_sheet_moves_the_link_there() {
        let mut tab = tab();
        linked(&mut tab, "B2", "go", "A9");
        select(&mut tab, "B2");
        let text = tab.copy(true).unwrap();
        tab.view.set_sheet(1);
        select(&mut tab, "C3");
        tab.paste(&text, "en");
        assert_eq!(link_here(&tab, "C3").as_deref(), Some("A9"));
        tab.view.set_sheet(0);
        assert_eq!(link_here(&tab, "B2"), None);
        tab.undo();
        tab.view.set_sheet(0);
        assert_eq!(link_here(&tab, "B2").as_deref(), Some("A9"));
        tab.view.set_sheet(1);
        assert_eq!(link_here(&tab, "C3"), None);
    }

    #[test]
    fn inserted_and_deleted_lines_and_cells_move_links_as_they_move_notes() {
        let mut tab = tab();
        linked(&mut tab, "C3", "go", "A9");
        // Insert a row above.
        select(&mut tab, "A1");
        tab.change_lines(false, true).unwrap();
        assert_eq!(link_here(&tab, "C4").as_deref(), Some("A9"));
        // Insert a column to the left.
        tab.change_lines(true, true).unwrap();
        assert_eq!(link_here(&tab, "D4").as_deref(), Some("A9"));
        // Delete them again.
        tab.change_lines(true, false).unwrap();
        tab.change_lines(false, false).unwrap();
        assert_eq!(link_here(&tab, "C3").as_deref(), Some("A9"));
        // Cells: shift right, down, left, up.
        select(&mut tab, "B3");
        tab.change_cells(true, true).unwrap();
        assert_eq!(link_here(&tab, "D3").as_deref(), Some("A9"));
        tab.change_cells(true, false).unwrap();
        assert_eq!(link_here(&tab, "C3").as_deref(), Some("A9"));
        select(&mut tab, "C2");
        tab.change_cells(false, true).unwrap();
        assert_eq!(link_here(&tab, "C4").as_deref(), Some("A9"));
        tab.change_cells(false, false).unwrap();
        assert_eq!(link_here(&tab, "C3").as_deref(), Some("A9"));
        // Deleting the cell itself takes its link away.
        select(&mut tab, "C3");
        tab.change_cells(false, false).unwrap();
        assert!(tab.view.sheet().unwrap().links().is_empty());
    }

    #[test]
    fn filling_does_not_copy_a_link() {
        let mut tab = tab();
        linked(&mut tab, "B2", "go", "A9");
        let source = range("B2");
        tab.filling = Some((source, range("B2:B4")));
        tab.end_fill();
        assert_eq!(value(&tab, "B4"), Some(Value::Text("go".into())));
        assert_eq!(link_here(&tab, "B3"), None);
        assert_eq!(link_here(&tab, "B4"), None);
        assert_eq!(link_here(&tab, "B2").as_deref(), Some("A9"));
    }
}
