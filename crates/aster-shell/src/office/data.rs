//! What a sheet tab does with conditional formats, data validation, sorting
//! by several levels and filter conditions (the commands behind the Data
//! menu, the conditional formatting menu and the filter list).
//!
//! Every command is one step of undo: a step keeps the rules of the sheet
//! as they were and as they became (`DataStep`), and undo and redo put the
//! one or the other back. Saving writes what a sheet's rules became (see
//! `Changes::conditionals` and `Changes::validations` of `aster-ooxml`).

use aster_sheets::cond::{Dxf, ExprEngine, Kind, Rule};
use aster_sheets::cond_edit::{CondRefusal, RuleId, RuleInfo, subtract};
use aster_sheets::filter::ColumnRule;
use aster_sheets::model::Sheet;
use aster_sheets::sort::{SortLevel, SortOptions};
use aster_sheets::validation::Allow;
use aster_sheets::{CellRange, CellRef, ErrorStyle, Validation, Value};

use super::{Change, Refusal, SheetTab, Step};
use aster_sheets::input;

/// The conditional formats and validation rules of one sheet before and
/// after a command.
#[derive(Debug, Clone)]
pub(super) struct DataStep {
    sheet: usize,
    cond: Option<(
        Vec<aster_sheets::cond::CondFormat>,
        Vec<aster_sheets::cond::CondFormat>,
    )>,
    valid: Option<(Vec<Validation>, Vec<Validation>)>,
}

/// A warning or information alert of a validation rule: the window asks
/// whether to keep the entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alert {
    pub style: ErrorStyle,
    pub title: String,
    /// Empty for the default message.
    pub message: String,
}

/// What the Manage Rules list can do with a rule.
#[derive(Debug, Clone)]
pub enum ManageOp {
    Delete(RuleId),
    /// Up (`true`) or down in the priorities.
    Move(RuleId, bool),
    Stop(RuleId, bool),
    Ranges(RuleId, Vec<CellRange>),
    Replace(RuleId, Box<Rule>),
}

/// What a column of a filter mostly holds: it decides which condition
/// filters the list offers (Number, Text or Date Filters).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnKind {
    Number,
    Text,
    Date,
}

/// What the sort dialog starts from.
#[derive(Debug, Clone, PartialEq)]
pub struct SortSetup {
    /// What is sorted, with its header row when it has one.
    pub range: CellRange,
    /// The first row looks like a header.
    pub header: bool,
    /// The selection is a part of a block of data: the whole block, which
    /// Excel offers to sort instead.
    pub expand: Option<CellRange>,
}

impl SheetTab {
    // --- Undo ---

    pub(super) fn put_data(&mut self, step: &DataStep, undo: bool) {
        let Some(target) = self.view.workbook_mut().sheets.get_mut(step.sheet) else {
            return;
        };
        if let Some((before, after)) = &step.cond {
            target.cond_formats = if undo { before } else { after }.clone();
        }
        if let Some((before, after)) = &step.valid {
            target.validations = if undo { before } else { after }.clone();
        }
        if step.cond.is_some() {
            self.conds_changed.insert(step.sheet);
        }
        if step.valid.is_some() {
            self.validations_changed.insert(step.sheet);
        }
    }

    /// Run `change` on the sheet in front; when it changed the sheet's
    /// conditional formats or validation rules, that is one step of undo.
    /// `None` when there is no such sheet.
    pub(super) fn rules_step<R>(
        &mut self,
        change: impl FnOnce(&mut Sheet) -> R,
    ) -> Option<(R, bool)> {
        self.view.cancel_edit();
        let sheet = self.view.sheet_index();
        let styles_before = self.view.workbook().styles.len();
        let target = self.view.workbook_mut().sheets.get_mut(sheet)?;
        let cond_before = target.cond_formats.clone();
        let valid_before = target.validations.clone();
        let result = change(target);
        let cond = (target.cond_formats != cond_before)
            .then(|| (cond_before, target.cond_formats.clone()));
        let valid = (target.validations != valid_before)
            .then(|| (valid_before, target.validations.clone()));
        let changed = cond.is_some() || valid.is_some();
        if changed {
            if cond.is_some() {
                self.conds_changed.insert(sheet);
            }
            if valid.is_some() {
                self.validations_changed.insert(sheet);
            }
            self.history.push(Step {
                styles_before,
                data: vec![DataStep { sheet, cond, valid }],
                ..Step::default()
            });
            self.refusal = None;
        }
        Some((result, changed))
    }

    // --- Conditional formats ---

    /// Put a rule on the selected cells, above the others, as the
    /// conditional formatting menu's items do. One undo step.
    pub fn add_cond_rule(&mut self, kind: Kind, dxf: Option<Dxf>) -> Result<(), CondRefusal> {
        let ranges = vec![self.view.selection()];
        let rule = Rule::new(kind, dxf);
        self.rules_step(|sheet| sheet.add_cond_rule(ranges, rule))
            .map_or(Err(CondRefusal::NoRange), |(result, _)| result)
    }

    /// Take the rules off the selected cells, or off the whole sheet.
    /// Whether anything changed. One undo step.
    pub fn clear_cond_rules(&mut self, whole_sheet: bool) -> bool {
        let selection = [self.view.selection()];
        self.rules_step(|sheet| {
            if whole_sheet {
                sheet.clear_all_cond()
            } else {
                sheet.clear_cond(&selection)
            }
        })
        .is_some_and(|(_, changed)| changed)
    }

    /// The sheet's rules, or those of the selection, from the top down.
    pub fn cond_rule_list(&self, whole_sheet: bool) -> Vec<RuleInfo> {
        let Some(sheet) = self.view.sheet() else {
            return Vec::new();
        };
        if whole_sheet {
            sheet.cond_rules()
        } else {
            sheet.cond_rules_at(&[self.view.selection()])
        }
    }

    /// One change of the Manage Rules list. One undo step.
    pub fn manage_cond_rule(&mut self, op: ManageOp) -> Result<bool, CondRefusal> {
        let (result, changed) = self
            .rules_step(|sheet| match op {
                ManageOp::Delete(id) => sheet.delete_cond_rule(id).map(|()| true),
                ManageOp::Move(id, up) => Ok(sheet.move_cond_rule(id, up)),
                ManageOp::Stop(id, stop) => sheet.set_cond_stop(id, stop).map(|()| true),
                ManageOp::Ranges(id, ranges) => sheet.set_cond_ranges(id, ranges).map(|()| true),
                ManageOp::Replace(id, rule) => sheet.replace_cond_rule(id, *rule).map(|()| true),
            })
            .ok_or(CondRefusal::Missing)?;
        result.map(|_| changed)
    }

    // --- Data validation ---

    /// The rule of the active cell, as the data validation dialog starts
    /// from it, and whether the selection holds cells under other rules
    /// (or some without any), which applying replaces.
    pub fn validation_setup(&self) -> (Validation, bool) {
        let sheet = self.view.sheet_index();
        let at = self.view.selected();
        let selection = self.view.selection();
        let Some(current) = self.view.sheet() else {
            return (Validation::default(), false);
        };
        let rule = self
            .view
            .workbook()
            .validation_at(sheet, at)
            .cloned()
            .unwrap_or_else(|| Validation {
                // Excel's dialog starts a new rule with "Ignore blank"
                // ticked; a rule that exists keeps what it has.
                allow_blank: true,
                ..Validation::default()
            });
        let touching: Vec<&Validation> = current
            .validations
            .iter()
            .filter(|v| v.ranges.iter().any(|r| r.intersects(&selection)))
            .collect();
        let mixed = match touching.as_slice() {
            [] => false,
            [one] => !one
                .ranges
                .iter()
                .any(|r| r.contains(selection.first) && r.contains(selection.last)),
            _ => true,
        };
        (rule, mixed)
    }

    /// Give the selected cells this rule (`None` takes the rules away,
    /// Excel's "Clear All"); other rules lose the selected cells. Whether
    /// anything changed. One undo step.
    pub fn set_validation(&mut self, rule: Option<Validation>) -> bool {
        let selection = self.view.selection();
        self.rules_step(|sheet| {
            let mut kept = Vec::with_capacity(sheet.validations.len() + 1);
            for mut old in std::mem::take(&mut sheet.validations) {
                if old.ranges.iter().any(|r| r.intersects(&selection)) {
                    old.ranges = old
                        .ranges
                        .iter()
                        .flat_map(|r| subtract(*r, selection))
                        .collect();
                }
                if !old.ranges.is_empty() {
                    kept.push(old);
                }
            }
            if let Some(mut rule) = rule
                && (rule.allow != Allow::Any || rule.has_input_message())
            {
                rule.ranges = vec![selection];
                kept.push(rule);
            }
            sheet.validations = kept;
        })
        .is_some_and(|(_, changed)| changed)
    }

    /// Circle the cells whose values their rule does not allow (Excel's
    /// "Circle Invalid Data"); how many there are. Not an undo step: the
    /// circles are only drawn.
    pub fn circle_invalid(&mut self) -> usize {
        self.view.cancel_edit();
        let sheet = self.view.sheet_index();
        let mut engine = aster_calc::ExprProbe::new();
        let cells = self
            .view
            .workbook()
            .invalid_cells(sheet, &mut engine, 10_000);
        let count = cells.len();
        self.view.set_circles(cells);
        count
    }

    /// Take the circles away.
    pub fn clear_circles(&mut self) -> bool {
        let had = !self.view.circles().is_empty();
        self.view.set_circles(Vec::new());
        had
    }

    /// What the active cell's rule refuses about `text`: its alert style
    /// and message, `None` when it is allowed. A custom rule is worked out
    /// with the entry in the cell for a moment.
    pub(super) fn refused_entry(
        &mut self,
        language: &str,
        at: CellRef,
        text: &str,
    ) -> Option<(ErrorStyle, String, String)> {
        let sheet = self.view.sheet_index();
        let custom = self
            .view
            .workbook()
            .validation_at(sheet, at)
            .is_some_and(|rule| rule.allow == Allow::Custom);
        let reading = self.reading(language);
        let mut placed: Vec<Change> = Vec::new();
        if custom {
            let (entry, look) = input::read(text, &reading);
            let workbook = self.view.workbook_mut();
            let cell = workbook.entry_cell(sheet, at, entry, look);
            placed = workbook.set_cells(sheet, vec![(at, cell)]);
        }
        // The tab's own probe: its copy of the workbook is brought up to
        // date row by row, not loaded again for each entry.
        let mut engine = std::mem::take(&mut self.validation_probe);
        engine.invalidate();
        let refused = self
            .view
            .workbook()
            .check_typed(sheet, at, text, &reading, &mut engine)
            .err()
            .map(|rule| (rule.style, rule.error_title.clone(), rule.error.clone()));
        if !placed.is_empty() {
            let back: Vec<Change> = placed.iter().map(Change::inverse).collect();
            self.view.workbook_mut().apply(&back);
        }
        // The entry went in and came out again: what the probe knows is
        // out of date.
        engine.invalidate();
        self.validation_probe = engine;
        refused
    }

    // --- Sorting ---

    /// What the sort dialog opens with: the block of data around the active
    /// cell (or the selection), whether its first row is a header, and the
    /// whole block when the selection is only a part of it.
    pub fn sort_setup(&self) -> SortSetup {
        let at = self.view.selected();
        let selection = self.view.selection();
        let Some(sheet) = self.view.sheet() else {
            return SortSetup {
                range: selection,
                header: false,
                expand: None,
            };
        };
        if selection.first == selection.last {
            let region = sheet.current_region(at);
            return SortSetup {
                range: region,
                header: sheet.has_header(region),
                expand: None,
            };
        }
        let region = sheet.current_region(selection.first);
        let expand = (region != selection
            && region.contains(selection.first)
            && region.contains(selection.last))
        .then_some(region);
        SortSetup {
            range: selection,
            header: sheet.has_header(selection),
            expand,
        }
    }

    /// The text of the header cell of column `col` in the first row of
    /// `range`; `None` when it has none.
    pub fn header_text(&self, range: CellRange, col: u32) -> Option<String> {
        let sheet = self.view.sheet()?;
        let cell = sheet.cell(CellRef::new(range.first.row, col))?;
        let text = self.view.workbook().input_text(cell);
        (!text.trim().is_empty()).then_some(text)
    }

    /// Sort `range` (which holds its header row when `header`) by several
    /// levels. One undo step; the sorted rows are selected.
    pub fn sort_by_levels(
        &mut self,
        range: CellRange,
        header: bool,
        levels: &[SortLevel],
        options: SortOptions,
    ) -> Result<Vec<Change>, Refusal> {
        self.view.cancel_edit();
        let sheet = self.view.sheet_index();
        let data = if !header {
            range
        } else if options.by_row {
            if range.cols() < 2 {
                return Ok(Vec::new());
            }
            CellRange::new(
                CellRef::new(range.first.row, range.first.col + 1),
                range.last,
            )
        } else {
            if range.rows() < 2 {
                return Ok(Vec::new());
            }
            CellRange::new(
                CellRef::new(range.first.row + 1, range.first.col),
                range.last,
            )
        };
        let changes = self.sort_levels_range(sheet, data, levels, options)?;
        // What was sorted is the list, header and all: it is what stays
        // selected, as in Excel, so that a Filter next goes on the header.
        if header && data != range && self.view.selection().first == data.first {
            let last = self.view.selection().last;
            self.view.select(range.first);
            self.view.extend_to(last);
        }
        Ok(changes)
    }

    // --- Filter conditions ---

    /// What the filter's column mostly holds.
    pub fn column_kind(&self, col: u32) -> ColumnKind {
        let Some(sheet) = self.view.sheet() else {
            return ColumnKind::Text;
        };
        let Some(filter) = &sheet.auto_filter else {
            return ColumnKind::Text;
        };
        let rows = filter.data_rows();
        let workbook = self.view.workbook();
        let (mut numbers, mut dates, mut texts) = (0u32, 0u32, 0u32);
        let column = CellRange::new(
            CellRef::new(*rows.start(), col),
            CellRef::new((*rows.end()).min(*rows.start() + 2_000), col),
        );
        for (_, cell) in sheet.cells_in(column) {
            match &cell.value {
                Value::Number(_) => {
                    if workbook.style(cell.style).format.date_order().is_some() {
                        dates += 1;
                    } else {
                        numbers += 1;
                    }
                }
                Value::Empty => {}
                _ => texts += 1,
            }
        }
        if dates > numbers && dates >= texts && dates > 0 {
            ColumnKind::Date
        } else if numbers > 0 && numbers >= texts {
            ColumnKind::Number
        } else {
            ColumnKind::Text
        }
    }

    /// The condition a column of the filter is filtered by.
    pub fn filter_rule(&self, col: u32) -> Option<ColumnRule> {
        self.view
            .sheet()?
            .auto_filter
            .as_ref()?
            .rules
            .get(&col)
            .cloned()
    }

    /// Whether the sheet's filter filters anything now.
    pub fn filter_is_active(&self) -> bool {
        self.view
            .sheet()
            .and_then(|s| s.auto_filter.as_ref())
            .is_some_and(|f| !f.columns.is_empty() || !f.rules.is_empty() || !f.others.is_empty())
    }

    /// Filter a column by a condition (`None` shows all of it). One undo
    /// step.
    pub fn filter_by_rule(&mut self, col: u32, rule: Option<ColumnRule>) -> bool {
        self.view.cancel_edit();
        let sheet = self.view.sheet_index();
        let Some(mut filter) = self.view.sheet().and_then(|s| s.auto_filter.clone()) else {
            return false;
        };
        filter.columns.remove(&col);
        filter.others.remove(&col);
        match rule {
            Some(rule) => filter.rules.insert(col, rule),
            None => filter.rules.remove(&col),
        };
        self.change_filter(sheet, Some(filter))
    }

    /// Show every row again and keep the filter buttons, as Excel's Clear.
    /// One undo step.
    pub fn clear_filter_conditions(&mut self) -> bool {
        self.view.cancel_edit();
        let sheet = self.view.sheet_index();
        let Some(mut filter) = self.view.sheet().and_then(|s| s.auto_filter.clone()) else {
            return false;
        };
        filter.columns.clear();
        filter.rules.clear();
        filter.others.clear();
        self.change_filter(sheet, Some(filter))
    }

    /// Work the filter out again, as Excel's Reapply, for cells that
    /// changed since. One undo step.
    pub fn reapply_filter(&mut self) -> bool {
        self.view.cancel_edit();
        let sheet = self.view.sheet_index();
        let Some(filter) = self.view.sheet().and_then(|s| s.auto_filter.clone()) else {
            return false;
        };
        self.change_filter(sheet, Some(filter))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme;
    use aster_sheets::cond::Period;
    use aster_sheets::cond_edit::Ranking;
    use aster_sheets::validation::Operator;
    use aster_sheets::{Workbook, filter::Condition, filter::FilterOp};
    use std::sync::Arc;

    fn at(text: &str) -> CellRef {
        CellRef::parse(text).unwrap()
    }

    fn tab() -> SheetTab {
        let sheet = aster_sheets::SheetBuilder::new("表", aster_sheets::SheetKind::Worksheet);
        let workbook = Workbook {
            sheets: vec![sheet.finish()],
            styles: vec![aster_sheets::CellStyle::default()],
            ..Workbook::default()
        };
        let tokens = theme::Tokens::of(theme::ThemeMode::Light);
        let mut tab = SheetTab::new(workbook, Arc::new(Vec::new()), None, &tokens);
        let rows: Vec<Vec<String>> = [
            ["名前", "点数"],
            ["大阪", "70"],
            ["東京", "95"],
            ["札幌", "40"],
            ["京都", "70"],
        ]
        .iter()
        .map(|r| r.iter().map(|c| (*c).to_owned()).collect())
        .collect();
        tab.type_cells(at("A1"), &rows, "ja");
        tab
    }

    fn select(tab: &mut SheetTab, range: &str) {
        let range = CellRange::parse(range).unwrap();
        tab.view.select(range.first);
        tab.view.extend_to(range.last);
    }

    #[test]
    fn a_rule_is_one_undo_step_and_is_marked_for_saving() {
        let mut tab = tab();
        select(&mut tab, "B2:B5");
        let depth = tab.history.depth();
        tab.add_cond_rule(
            Ranking::Top(1).kind(),
            Some(aster_sheets::cond_edit::Preset::ALL[0].dxf()),
        )
        .unwrap();
        assert_eq!(tab.history.depth(), depth + 1);
        assert_eq!(tab.view.sheet().unwrap().cond_rule_count(), 1);
        assert!(tab.conds_changed.contains(&0));
        assert!(tab.save_changes().conditionals.contains(&0));
        tab.undo();
        assert_eq!(tab.view.sheet().unwrap().cond_rule_count(), 0);
        tab.redo();
        assert_eq!(tab.view.sheet().unwrap().cond_rule_count(), 1);
        // Clearing the selection takes the rule off; undo brings it back.
        assert!(tab.clear_cond_rules(false));
        assert_eq!(tab.view.sheet().unwrap().cond_rule_count(), 0);
        tab.undo();
        assert_eq!(tab.cond_rule_list(true).len(), 1);
        let id = tab.cond_rule_list(true)[0].id;
        assert_eq!(tab.manage_cond_rule(ManageOp::Stop(id, true)), Ok(true));
        assert!(tab.cond_rule_list(true)[0].rule.stop_if_true);
        assert_eq!(
            tab.manage_cond_rule(ManageOp::Delete(RuleId { block: 9, rule: 0 })),
            Err(CondRefusal::Missing)
        );
        // Dates need no data: the rule is only added.
        assert!(
            tab.add_cond_rule(Kind::TimePeriod(Period::Today), None)
                .is_ok()
        );
    }

    #[test]
    fn validation_replaces_what_the_selection_held_and_undoes() {
        let mut tab = tab();
        select(&mut tab, "B2:B5");
        let rule = Validation {
            allow: Allow::Whole,
            operator: Operator::Between,
            first: "0".into(),
            second: "100".into(),
            ..Validation::default()
        };
        assert!(tab.set_validation(Some(rule.clone())));
        assert!(tab.validations_changed.contains(&0));
        // A narrower selection inside takes its cells out of the old rule.
        select(&mut tab, "B3");
        let (shown, mixed) = tab.validation_setup();
        assert_eq!(shown.allow, Allow::Whole);
        assert!(!mixed);
        assert!(tab.set_validation(None));
        let ranges: Vec<String> = tab.view.sheet().unwrap().validations[0]
            .ranges
            .iter()
            .map(|r| r.to_string())
            .collect();
        assert_eq!(ranges, ["B2", "B4:B5"]);
        select(&mut tab, "B2:B5");
        assert!(tab.validation_setup().1, "cells under different settings");
        tab.undo();
        tab.undo();
        assert!(tab.view.sheet().unwrap().validations.is_empty());
        // A whole number rule refuses text and a custom one is evaluated.
        tab.redo();
        select(&mut tab, "B2");
        assert!(tab.refused_entry("ja", at("B2"), "abc").is_some());
        assert!(tab.refused_entry("ja", at("B2"), "50").is_none());
        select(&mut tab, "C2");
        let custom = Validation {
            allow: Allow::Custom,
            first: "C2>B2".into(),
            ..Validation::default()
        };
        assert!(tab.set_validation(Some(custom)));
        assert!(tab.refused_entry("ja", at("C2"), "50").is_some());
        assert!(tab.refused_entry("ja", at("C2"), "99").is_none());
        assert!(
            tab.view.sheet().unwrap().cell(at("C2")).is_none(),
            "the cell is as it was"
        );
        // Circling finds what a rule does not allow.
        select(&mut tab, "B2");
        tab.view
            .workbook_mut()
            .sheets
            .get_mut(0)
            .unwrap()
            .validations
            .clear();
        let strict = Validation {
            allow: Allow::Whole,
            operator: Operator::Greater,
            first: "60".into(),
            ..Validation::default()
        };
        select(&mut tab, "B2:B5");
        tab.set_validation(Some(strict));
        assert_eq!(tab.circle_invalid(), 1);
        assert!(tab.clear_circles());
    }

    #[test]
    fn a_sort_by_two_levels_is_one_step() {
        let mut tab = tab();
        let setup = {
            select(&mut tab, "B2");
            tab.sort_setup()
        };
        assert_eq!(setup.range, CellRange::parse("A1:B5").unwrap());
        assert!(setup.header);
        let levels = [SortLevel::new(1, true), SortLevel::new(0, false)];
        let depth = tab.history.depth();
        tab.sort_by_levels(setup.range, true, &levels, SortOptions::default())
            .unwrap();
        assert_eq!(tab.history.depth(), depth + 1);
        let names: Vec<String> = (2..=5)
            .map(|row| {
                let cell = tab
                    .view
                    .sheet()
                    .unwrap()
                    .cell(at(&format!("A{row}")))
                    .unwrap();
                tab.view.workbook().input_text(cell)
            })
            .collect();
        assert_eq!(names, ["東京", "京都", "大阪", "札幌"]);
        tab.undo();
        let first = tab.view.sheet().unwrap().cell(at("A2")).unwrap();
        assert_eq!(tab.view.workbook().input_text(first), "大阪");
    }

    #[test]
    fn a_filter_condition_hides_rows_and_undoes() {
        let mut tab = tab();
        select(&mut tab, "A1");
        assert!(tab.toggle_filter());
        assert_eq!(tab.column_kind(1), ColumnKind::Number);
        assert_eq!(tab.column_kind(0), ColumnKind::Text);
        let rule = ColumnRule::Custom {
            first: Condition {
                op: FilterOp::Greater,
                value: "60".into(),
            },
            second: None,
        };
        assert!(tab.filter_by_rule(1, Some(rule.clone())));
        assert!(tab.filter_is_active());
        assert_eq!(tab.filter_rule(1), Some(rule));
        let hidden = |tab: &SheetTab| {
            tab.view
                .sheet()
                .unwrap()
                .auto_filter
                .as_ref()
                .unwrap()
                .hidden
                .len()
        };
        assert_eq!(hidden(&tab), 1);
        assert!(tab.filter_by_rule(1, Some(ColumnRule::Average { above: false })));
        assert_eq!(hidden(&tab), 3);
        assert!(tab.clear_filter_conditions());
        assert_eq!(hidden(&tab), 0);
        assert!(!tab.filter_is_active());
        tab.undo();
        assert_eq!(hidden(&tab), 3);
        // A value changes; reapplying works the filter out again.
        tab.view.workbook_mut().set_cells(
            0,
            vec![(
                at("B3"),
                Some(aster_sheets::Cell::new(1, Value::Number(1.0))),
            )],
        );
        assert!(tab.reapply_filter());
        assert_eq!(hidden(&tab), 2);
    }

    /// Date filters count from the day the tab was told, not from UTC.
    #[test]
    fn date_filters_follow_the_day_the_tab_was_given() {
        use aster_sheets::filter::DateFilter;
        let mut tab = tab();
        let day = |d: u32| aster_sheets::date_serial(2026, 12, d, false).unwrap();
        // Dates in column C, a header above them.
        let mut cells = vec![(
            at("C1"),
            Some(aster_sheets::Cell::new(2, Value::Text("日付".into()))),
        )];
        for (row, d) in [4u32, 5, 5, 6, 20].into_iter().enumerate() {
            cells.push((
                CellRef::new(row as u32 + 1, 2),
                Some(aster_sheets::Cell::new(2, Value::Number(day(d)))),
            ));
        }
        tab.view.workbook_mut().set_cells(0, cells);
        select(&mut tab, "A1:C6");
        assert!(tab.toggle_filter());
        tab.set_today((2026, 12, 5));
        assert!(tab.filter_by_rule(2, Some(ColumnRule::Dates(DateFilter::Today))));
        let hidden = |tab: &SheetTab| -> Vec<u32> {
            tab.view
                .sheet()
                .unwrap()
                .auto_filter
                .as_ref()
                .unwrap()
                .hidden
                .iter()
                .copied()
                .collect()
        };
        // Rows 2, 5 and 6 (the 4th, 6th and 20th) are not today.
        assert_eq!(hidden(&tab), [1, 4, 5]);
        // The next day: the filter counts from it when it is applied again.
        tab.set_today((2026, 12, 6));
        assert!(tab.reapply_filter());
        assert_eq!(hidden(&tab), [1, 2, 3, 5]);
        // Yesterday of the 6th is the 5th.
        assert!(tab.filter_by_rule(2, Some(ColumnRule::Dates(DateFilter::Yesterday))));
        assert_eq!(hidden(&tab), [1, 4, 5]);
    }

    /// Typing into a cell with a custom rule keeps one probe for the tab:
    /// the workbook is not loaded into a new engine for each entry.
    #[test]
    fn a_custom_rule_is_checked_with_the_probe_of_the_tab() {
        use aster_sheets::validation::Allow;
        let mut tab = tab();
        // 400,000 cells: 4,000 rows of 100.
        let mut cells = Vec::new();
        for row in 10..4_010u32 {
            for col in 3..103u32 {
                cells.push((
                    CellRef::new(row, col),
                    Some(aster_sheets::Cell::new(
                        col,
                        Value::Number(f64::from(row * col)),
                    )),
                ));
            }
        }
        tab.view.workbook_mut().set_cells(0, cells);
        select(&mut tab, "E1");
        let rule = Validation {
            allow: Allow::Custom,
            first: "ISNUMBER(E1)".to_owned(),
            ..Validation::default()
        };
        assert!(tab.set_validation(Some(rule)));
        let entries = ["12", "abc", "7", "x1", "3"];
        let refused = |tab: &mut SheetTab| -> Vec<bool> {
            entries
                .iter()
                .map(|text| tab.refused_entry("en-US", at("E1"), text).is_some())
                .collect()
        };
        // One probe for the tab: the first entry loads the workbook, the
        // rest only bring it up to date.
        let started = std::time::Instant::now();
        let after = refused(&mut tab);
        let after_time = started.elapsed();
        assert_eq!(after, [false, true, false, true, false]);
        // What it was: a new probe for each entry.
        let started = std::time::Instant::now();
        let mut before = Vec::new();
        for text in entries {
            tab.validation_probe = aster_calc::ExprProbe::new();
            before.push(tab.refused_entry("en-US", at("E1"), text).is_some());
        }
        let before_time = started.elapsed();
        assert_eq!(before, after);
        println!(
            "five entries on 400,000 cells: {after_time:?} with one probe, {before_time:?} with a new one each"
        );
        assert!(after_time < before_time, "{after_time:?} {before_time:?}");
    }

    #[test]
    fn a_new_validation_rule_ignores_blanks_and_an_existing_one_keeps_its_own() {
        let mut tab = tab();
        select(&mut tab, "B2");
        assert!(tab.validation_setup().0.allow_blank, "new: ticked");
        let rule = Validation {
            allow: Allow::Whole,
            allow_blank: false,
            ..Validation::default()
        };
        assert!(tab.set_validation(Some(rule)));
        assert!(!tab.validation_setup().0.allow_blank, "kept as stored");
        select(&mut tab, "D4");
        assert!(tab.validation_setup().0.allow_blank);
    }

    #[test]
    fn the_sort_dialog_guesses_the_header_and_the_sorted_list_stays_selected_with_it() {
        let mut tab = tab();
        // Text over text in column A, numbers only in B: still a header.
        select(&mut tab, "A3");
        assert!(tab.sort_setup().header);
        // A plain list of text has none; neither does a row of numbers.
        let mut plain = tab_of(&[["b", "x"], ["a", "y"], ["c", "z"]]);
        select(&mut plain, "A2");
        assert!(!plain.sort_setup().header);
        let mut numbers = tab_of(&[["3", "1"], ["2", "5"]]);
        select(&mut numbers, "A1");
        assert!(!numbers.sort_setup().header);
        // The sort leaves the whole list selected, header row included.
        select(&mut tab, "B5");
        let setup = tab.sort_setup();
        assert!(setup.header);
        let levels = [SortLevel::new(1, true)];
        tab.sort_by_levels(setup.range, true, &levels, SortOptions::default())
            .unwrap();
        assert_eq!(tab.view.selection(), CellRange::parse("A1:B5").unwrap());
        // The toolbar's sort does the same.
        select(&mut tab, "B3");
        tab.sort(false).unwrap();
        assert_eq!(tab.view.selection(), CellRange::parse("A1:B5").unwrap());
    }

    fn tab_of(rows: &[[&str; 2]]) -> SheetTab {
        let mut tab = tab();
        tab.view.select(at("A1"));
        tab.view.extend_to(at("B9"));
        tab.clear_selection();
        let rows: Vec<Vec<String>> = rows
            .iter()
            .map(|r| r.iter().map(|c| (*c).to_owned()).collect())
            .collect();
        tab.type_cells(at("A1"), &rows, "ja");
        tab
    }
}
