//! Data validation: what may be typed into cells, and the lists Excel offers
//! in a cell's drop-down arrow.
//!
//! A [`Validation`] is one rule on some cells, of one of Excel's kinds
//! ([`Allow`]): any value, a whole number or decimal, a list, a date, a
//! time, a text length or a custom formula, each but the first two kinds
//! with an operator and its limits as the file writes them (formulas). An
//! entry is checked as typed ([`Workbook::check_typed`]); cells already
//! filled are checked by [`Workbook::invalid_cells`] (Excel's "Circle
//! Invalid Data"). A rule also carries the input message shown when its
//! cell is selected and the error alert's style and words.

use crate::address::{CellRange, CellRef};
use crate::cond::{ExprEngine, NoEngine};
use crate::format;
use crate::input::{Entry, Reading};
use crate::model::{Sheet, Value, Workbook};

/// What the rule does with a value that is not allowed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ErrorStyle {
    /// The value is refused.
    #[default]
    Stop,
    /// Excel asks whether to keep it; the shell asks too.
    Warning,
    /// Excel tells, then keeps it; the shell tells too.
    Information,
}

/// What a rule lets through (Excel's "Allow").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Allow {
    /// Any value: the rule is only there for its input message.
    #[default]
    Any,
    Whole,
    Decimal,
    List,
    Date,
    Time,
    /// The length of the text.
    Length,
    /// A formula that must come out true.
    Custom,
}

impl Allow {
    /// The `type` attribute of the file.
    pub fn name(self) -> &'static str {
        match self {
            Allow::Any => "none",
            Allow::Whole => "whole",
            Allow::Decimal => "decimal",
            Allow::List => "list",
            Allow::Date => "date",
            Allow::Time => "time",
            Allow::Length => "textLength",
            Allow::Custom => "custom",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "none" => Allow::Any,
            "whole" => Allow::Whole,
            "decimal" => Allow::Decimal,
            "list" => Allow::List,
            "date" => Allow::Date,
            "time" => Allow::Time,
            "textLength" => Allow::Length,
            "custom" => Allow::Custom,
            _ => return None,
        })
    }

    /// The kind takes an operator and limits.
    pub fn compares(self) -> bool {
        matches!(
            self,
            Allow::Whole | Allow::Decimal | Allow::Date | Allow::Time | Allow::Length
        )
    }
}

/// How the value is measured against the limits (Excel's "Data").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Operator {
    #[default]
    Between,
    NotBetween,
    Equal,
    NotEqual,
    Greater,
    Less,
    GreaterEqual,
    LessEqual,
}

impl Operator {
    pub const ALL: [Operator; 8] = [
        Operator::Between,
        Operator::NotBetween,
        Operator::Equal,
        Operator::NotEqual,
        Operator::Greater,
        Operator::Less,
        Operator::GreaterEqual,
        Operator::LessEqual,
    ];

    /// The `operator` attribute of the file.
    pub fn name(self) -> &'static str {
        match self {
            Operator::Between => "between",
            Operator::NotBetween => "notBetween",
            Operator::Equal => "equal",
            Operator::NotEqual => "notEqual",
            Operator::Greater => "greaterThan",
            Operator::Less => "lessThan",
            Operator::GreaterEqual => "greaterThanOrEqual",
            Operator::LessEqual => "lessThanOrEqual",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|o| o.name() == name)
    }

    /// Two limits are needed.
    pub fn two(self) -> bool {
        matches!(self, Operator::Between | Operator::NotBetween)
    }

    fn holds(self, value: f64, first: f64, second: f64) -> bool {
        match self {
            Operator::Between => value >= first && value <= second,
            Operator::NotBetween => value < first || value > second,
            Operator::Equal => value == first,
            Operator::NotEqual => value != first,
            Operator::Greater => value > first,
            Operator::Less => value < first,
            Operator::GreaterEqual => value >= first,
            Operator::LessEqual => value <= first,
        }
    }
}

/// Where a list's values come from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListSource {
    /// Typed into the rule: `"Yes,No,Maybe"`.
    Items(Vec<String>),
    /// A range, a defined name or another formula, as the file writes it
    /// (`$A$1:$A$3`, `Lists!$B$2:$B$9`, `Colours`).
    Formula(String),
}

/// A rule on some cells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Validation {
    pub ranges: Vec<CellRange>,
    pub allow: Allow,
    /// For the kinds that compare.
    pub operator: Operator,
    /// The limits (or, for a custom rule, the formula in `first`), as the
    /// file writes them: a number, a reference or a formula without `=`.
    pub first: String,
    pub second: String,
    /// The values of a list rule.
    pub source: ListSource,
    /// An empty entry is allowed.
    pub allow_blank: bool,
    /// The arrow is shown (Excel's "In-cell dropdown").
    pub show_arrow: bool,
    /// A value that is not allowed is checked at all (Excel's "Show error
    /// alert"); without it anything may be typed.
    pub show_error: bool,
    pub style: ErrorStyle,
    pub error_title: String,
    /// What the rule says to a refused value; empty for the default.
    pub error: String,
    /// The input message is shown when a cell of the rule is selected.
    pub show_input: bool,
    pub input_title: String,
    pub input: String,
}

impl Default for Validation {
    fn default() -> Self {
        Validation {
            ranges: Vec::new(),
            allow: Allow::Any,
            operator: Operator::Between,
            first: String::new(),
            second: String::new(),
            source: ListSource::Items(Vec::new()),
            allow_blank: false,
            show_arrow: true,
            // Excel's own dialog starts with the alert on.
            show_error: true,
            style: ErrorStyle::Stop,
            error_title: String::new(),
            error: String::new(),
            show_input: true,
            input_title: String::new(),
            input: String::new(),
        }
    }
}

impl Validation {
    pub fn covers(&self, at: CellRef) -> bool {
        self.ranges.iter().any(|range| range.contains(at))
    }

    /// The rule is a list.
    pub fn is_list(&self) -> bool {
        self.allow == Allow::List
    }

    /// The rule says something when its cell is selected.
    pub fn has_input_message(&self) -> bool {
        self.show_input && !(self.input_title.is_empty() && self.input.is_empty())
    }
}

/// A range written in a formula: `$A$1:$A$3`, `Lists!A1:A9`,
/// `'My list'!$B$2`. The sheet's name, if there is one, and the cells.
pub fn parse_range(text: &str) -> Option<(Option<String>, CellRange)> {
    let text = text.trim().trim_start_matches('=');
    let (sheet, cells) = match text.rsplit_once('!') {
        Some((sheet, cells)) => {
            let name = match sheet.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
                Some(quoted) => quoted.replace("''", "'"),
                None => sheet.to_owned(),
            };
            (Some(name), cells)
        }
        None => (None, text),
    };
    let cells: String = cells.chars().filter(|c| *c != '$').collect();
    CellRange::parse(&cells).map(|range| (sheet, range))
}

impl Workbook {
    /// The list rule that applies to a cell of a sheet (of its merged
    /// area's first cell).
    pub fn validation_at(&self, sheet: usize, at: CellRef) -> Option<&Validation> {
        let target = self.sheets.get(sheet)?;
        let at = target.merge_at(at).map_or(at, |m| m.first);
        target.validations.iter().find(|rule| rule.covers(at))
    }

    /// The values a rule offers, as text. `None` when they cannot be told
    /// (a formula that is not a range or a name for one).
    pub fn list_items(&self, sheet: usize, rule: &Validation) -> Option<Vec<String>> {
        let items = match &rule.source {
            ListSource::Items(items) => items.clone(),
            ListSource::Formula(formula) => {
                let (name, range) = self.resolve(sheet, formula, 0)?;
                let source = match name {
                    Some(name) => self
                        .sheets
                        .iter()
                        .find(|s| s.name.eq_ignore_ascii_case(&name) || s.name == name)?,
                    None => self.sheets.get(sheet)?,
                };
                // A list is a single row or column; more is read row by row.
                let mut items = Vec::new();
                for row in range.first.row..=range.last.row.min(range.first.row + 10_000) {
                    for col in range.first.col..=range.last.col.min(range.first.col + 1_000) {
                        let text = source
                            .cell(CellRef::new(row, col))
                            .and_then(|cell| self.display(cell))
                            .map(|d| d.text)
                            .unwrap_or_default();
                        if !text.is_empty() {
                            items.push(text);
                        }
                    }
                }
                items
            }
        };
        Some(items)
    }

    /// A range or a name of one, followed through defined names.
    fn resolve(
        &self,
        sheet: usize,
        formula: &str,
        depth: u8,
    ) -> Option<(Option<String>, CellRange)> {
        if let Some(found) = parse_range(formula) {
            return Some(found);
        }
        if depth > 3 {
            return None;
        }
        let name = formula.trim().trim_start_matches('=');
        let defined = self
            .names
            .iter()
            .find(|n| n.local == Some(sheet) && n.name.eq_ignore_ascii_case(name))
            .or_else(|| {
                self.names
                    .iter()
                    .find(|n| n.local.is_none() && n.name.eq_ignore_ascii_case(name))
            })?;
        self.resolve(sheet, &defined.formula, depth + 1)
    }

    /// Whether a typed entry may go into a cell, read as a date would be in
    /// the year-first order, by rules that need no formula engine. `Err`
    /// with the rule when the cell has a rule that checks entries and the
    /// entry is not allowed.
    pub fn check_entry(&self, sheet: usize, at: CellRef, text: &str) -> Result<(), &Validation> {
        let reading = Reading {
            order: format::DateOrder::Ymd,
            date1904: self.date1904,
            this_year: 2026,
        };
        self.check_typed(sheet, at, text, &reading, &mut NoEngine)
    }

    /// Whether what was typed into a cell may be kept. `engine` evaluates
    /// the formulas of limits and of custom rules; for a custom rule the
    /// cell must already hold the entry (the caller puts it there and takes
    /// it away again when the entry is refused).
    pub fn check_typed(
        &self,
        sheet: usize,
        at: CellRef,
        text: &str,
        reading: &Reading,
        engine: &mut dyn ExprEngine,
    ) -> Result<(), &Validation> {
        let Some(rule) = self.validation_at(sheet, at) else {
            return Ok(());
        };
        // Clearing a cell is never refused, and a formula is let through:
        // Excel checks what the person types, and its result is not typed.
        if !rule.show_error || text.is_empty() {
            return Ok(());
        }
        let value = match crate::input::read(text, reading).0 {
            Entry::Value(value) => value,
            Entry::Empty | Entry::Formula(_) => return Ok(()),
        };
        // A typed value is text as typed, a number or a logical value; the
        // length of a number is that of what was typed.
        if self.allows(rule, sheet, at, text, &value, engine) {
            Ok(())
        } else {
            Err(rule)
        }
    }

    /// Whether `value`, written as `text`, passes `rule` in cell `at`.
    /// What cannot be worked out (a limit that is a formula the engine
    /// cannot evaluate) lets it pass.
    fn allows(
        &self,
        rule: &Validation,
        sheet: usize,
        at: CellRef,
        text: &str,
        value: &Value,
        engine: &mut dyn ExprEngine,
    ) -> bool {
        match rule.allow {
            Allow::Any => true,
            Allow::List => {
                let Some(items) = self.list_items(sheet, rule) else {
                    return true;
                };
                let exact = matches!(rule.source, ListSource::Items(_));
                let wanted = if exact {
                    text.to_owned()
                } else {
                    text.to_lowercase()
                };
                items.iter().any(|item| {
                    if exact {
                        *item == wanted
                    } else {
                        item.to_lowercase() == wanted
                    }
                })
            }
            Allow::Custom => match self.limit(sheet, at, &rule.first, engine) {
                Some(Value::Bool(b)) => b,
                Some(Value::Number(n)) => n != 0.0,
                // Text and errors are not true.
                Some(_) => false,
                None => true,
            },
            Allow::Length => {
                let length = text.chars().count() as f64;
                self.compare(rule, sheet, at, length, engine)
            }
            Allow::Whole | Allow::Decimal | Allow::Date | Allow::Time => {
                let Value::Number(n) = value else {
                    return false;
                };
                if rule.allow == Allow::Whole && n.fract() != 0.0 {
                    return false;
                }
                self.compare(rule, sheet, at, *n, engine)
            }
        }
    }

    fn compare(
        &self,
        rule: &Validation,
        sheet: usize,
        at: CellRef,
        value: f64,
        engine: &mut dyn ExprEngine,
    ) -> bool {
        let number =
            |text: &str, engine: &mut dyn ExprEngine| match self.limit(sheet, at, text, engine) {
                Some(Value::Number(n)) => Some(n),
                _ => None,
            };
        let Some(first) = number(&rule.first, engine) else {
            return true;
        };
        let second = if rule.operator.two() {
            let Some(second) = number(&rule.second, engine) else {
                return true;
            };
            second
        } else {
            0.0
        };
        rule.operator.holds(value, first, second)
    }

    /// The value of a limit: a number, a quoted text, a cell, or whatever
    /// the engine makes of a formula.
    fn limit(
        &self,
        sheet: usize,
        at: CellRef,
        formula: &str,
        engine: &mut dyn ExprEngine,
    ) -> Option<Value> {
        let formula = formula.trim().trim_start_matches('=').trim();
        if formula.is_empty() {
            return None;
        }
        if let Ok(n) = formula.parse::<f64>() {
            return n.is_finite().then_some(Value::Number(n));
        }
        // A single cell is read from the workbook.
        if let Some((name, range)) = parse_range(formula)
            && range.first == range.last
            && !formula.contains('(')
        {
            let target = match name {
                Some(name) => self
                    .sheets
                    .iter()
                    .find(|s| s.name.eq_ignore_ascii_case(&name)),
                None => self.sheets.get(sheet),
            }?;
            return Some(
                target
                    .cell(range.first)
                    .map_or(Value::Empty, |cell| cell.value.clone()),
            );
        }
        engine.evaluate(self, sheet, formula, at)
    }

    /// The cells of a sheet that hold something their rule does not allow
    /// (Excel's "Circle Invalid Data"), at most `limit` of them, in order.
    /// Empty cells are not looked at.
    pub fn invalid_cells(
        &self,
        sheet: usize,
        engine: &mut dyn ExprEngine,
        limit: usize,
    ) -> Vec<CellRef> {
        let Some(target) = self.sheets.get(sheet) else {
            return Vec::new();
        };
        let mut found = Vec::new();
        let mut looked = 0usize;
        for rule in &target.validations {
            if rule.allow == Allow::Any {
                continue;
            }
            for range in &rule.ranges {
                for (at, cell) in target.cells_in(*range) {
                    looked += 1;
                    if looked > MAX_CHECKED || found.len() >= limit {
                        found.sort();
                        found.dedup();
                        return found;
                    }
                    if cell.is_blank() || self.validation_at(sheet, at) != Some(rule) {
                        continue;
                    }
                    let text = self.display(cell).map(|d| d.text).unwrap_or_default();
                    if !self.allows(rule, sheet, at, &text, &cell.value, engine) {
                        found.push(at);
                    }
                }
            }
        }
        found.sort();
        found.dedup();
        found
    }
}

/// Most cells looked at when circling invalid data.
const MAX_CHECKED: usize = 500_000;

impl Sheet {
    /// Whether the cell shows a drop-down arrow when it is the active one.
    pub fn has_dropdown(&self, at: CellRef) -> bool {
        let at = self.merge_at(at).map_or(at, |m| m.first);
        self.validations
            .iter()
            .any(|rule| rule.is_list() && rule.show_arrow && rule.covers(at))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Cell, SheetBuilder, SheetKind, Value};

    fn rule(source: ListSource) -> Validation {
        Validation {
            ranges: vec![CellRange::parse("B2:B5").unwrap()],
            allow: Allow::List,
            source,
            allow_blank: true,
            ..Validation::default()
        }
    }

    fn book(rule: Validation) -> Workbook {
        let mut data = SheetBuilder::new("数据", SheetKind::Worksheet);
        data.validations.push(rule);
        let mut lists = SheetBuilder::new("Lists", SheetKind::Worksheet);
        for (row, text) in ["Red", "Green", "Blue"].iter().enumerate() {
            lists.push(row as u32, Cell::new(2, Value::Text((*text).into())));
        }
        Workbook {
            sheets: vec![data.finish(), lists.finish()],
            names: vec![crate::model::DefinedName {
                name: "Colours".to_owned(),
                local: None,
                formula: "Lists!$C$1:$C$3".to_owned(),
            }],
            ..Workbook::default()
        }
    }

    #[test]
    fn ranges_are_read_with_sheets_dollars_and_quotes() {
        assert_eq!(
            parse_range("$A$1:$A$3"),
            Some((None, CellRange::parse("A1:A3").unwrap()))
        );
        assert_eq!(
            parse_range("'My ''list'!$B$2"),
            Some((Some("My 'list".to_owned()), CellRange::parse("B2").unwrap()))
        );
        assert_eq!(parse_range("Colours"), None);
    }

    #[test]
    fn typed_lists_are_exact_and_range_lists_ignore_case() {
        let at = CellRef::parse("B3").unwrap();
        let typed = book(rule(ListSource::Items(vec!["是".into(), "否".into()])));
        assert!(typed.sheets[0].has_dropdown(at));
        assert!(!typed.sheets[0].has_dropdown(CellRef::parse("C3").unwrap()));
        assert_eq!(typed.check_entry(0, at, "是"), Ok(()));
        assert!(typed.check_entry(0, at, "也许").is_err());
        assert_eq!(typed.check_entry(0, at, ""), Ok(()), "empty entries pass");
        let range = book(rule(ListSource::Formula("Lists!$C$1:$C$3".into())));
        assert_eq!(
            range.list_items(0, &range.sheets[0].validations[0]),
            Some(vec!["Red".into(), "Green".into(), "Blue".into()])
        );
        assert_eq!(range.check_entry(0, at, "green"), Ok(()));
        assert!(range.check_entry(0, at, "Pink").is_err());
        let named = book(rule(ListSource::Formula("Colours".into())));
        assert_eq!(named.check_entry(0, at, "Blue"), Ok(()));
        assert!(named.check_entry(0, at, "Pink").is_err());
        // Outside the rule's cells, or with the alert off, anything goes.
        assert_eq!(
            named.check_entry(0, CellRef::parse("A1").unwrap(), "Pink"),
            Ok(())
        );
        let mut quiet = rule(ListSource::Items(vec!["a".into()]));
        quiet.show_error = false;
        assert_eq!(book(quiet).check_entry(0, at, "z"), Ok(()));
        // A formula that is no range allows anything and offers nothing.
        let other = book(rule(ListSource::Formula("INDIRECT(\"A1\")".into())));
        assert_eq!(other.check_entry(0, at, "z"), Ok(()));
        assert_eq!(other.list_items(0, &other.sheets[0].validations[0]), None);
    }

    #[test]
    fn rules_and_their_lists_follow_inserted_and_deleted_lines() {
        use crate::structure::Lines;
        let mut workbook = book(rule(ListSource::Formula("Lists!$C$1:$C$3".into())));
        // Two rows inserted above the rule's cells, one above the list.
        workbook.restructure(
            0,
            &Lines {
                columns: false,
                at: 0,
                count: 2,
                insert: true,
            },
        );
        workbook.restructure(
            1,
            &Lines {
                columns: false,
                at: 0,
                count: 1,
                insert: true,
            },
        );
        let rule = &workbook.sheets[0].validations[0];
        assert_eq!(rule.ranges, [CellRange::parse("B4:B7").unwrap()]);
        assert_eq!(rule.source, ListSource::Formula("Lists!$C$2:$C$4".into()));
        assert_eq!(
            workbook.list_items(0, rule),
            Some(vec!["Red".into(), "Green".into(), "Blue".into()])
        );
        // Deleting all of the rule's cells takes the rule away.
        workbook.restructure(
            0,
            &Lines {
                columns: false,
                at: 3,
                count: 4,
                insert: false,
            },
        );
        assert!(workbook.sheets[0].validations.is_empty());
    }

    fn typed_rule(allow: Allow, operator: Operator, first: &str, second: &str) -> Validation {
        Validation {
            ranges: vec![CellRange::parse("B2:B5").unwrap()],
            allow,
            operator,
            first: first.to_owned(),
            second: second.to_owned(),
            ..Validation::default()
        }
    }

    fn passes(book: &Workbook, text: &str) -> bool {
        book.check_entry(0, CellRef::parse("B3").unwrap(), text)
            .is_ok()
    }

    #[test]
    fn whole_numbers_and_decimals_are_measured_against_their_limits() {
        let whole = book(typed_rule(Allow::Whole, Operator::Between, "1", "10"));
        assert!(passes(&whole, "5"));
        assert!(passes(&whole, "10"));
        assert!(!passes(&whole, "11"));
        assert!(!passes(&whole, "2.5"), "not whole");
        assert!(!passes(&whole, "abc"), "text is not a number");
        let outside = book(typed_rule(Allow::Decimal, Operator::NotBetween, "1", "10"));
        assert!(passes(&outside, "0.5"));
        assert!(!passes(&outside, "5.5"));
        for (op, yes, no) in [
            (Operator::Equal, "3", "4"),
            (Operator::NotEqual, "4", "3"),
            (Operator::Greater, "4", "3"),
            (Operator::Less, "2", "3"),
            (Operator::GreaterEqual, "3", "2"),
            (Operator::LessEqual, "3", "4"),
        ] {
            let book = book(typed_rule(Allow::Decimal, op, "3", ""));
            assert!(passes(&book, yes), "{op:?} {yes}");
            assert!(!passes(&book, no), "{op:?} {no}");
        }
    }

    #[test]
    fn dates_times_and_text_lengths() {
        // 2026-01-01 is 46023.
        let dates = book(typed_rule(Allow::Date, Operator::GreaterEqual, "46023", ""));
        assert!(passes(&dates, "2026/1/1"));
        assert!(passes(&dates, "2026/6/30"));
        assert!(!passes(&dates, "2025/12/31"));
        assert!(!passes(&dates, "soon"));
        let times = book(typed_rule(Allow::Time, Operator::Less, "0.5", ""));
        assert!(passes(&times, "9:00"));
        assert!(!passes(&times, "13:00"));
        let length = book(typed_rule(Allow::Length, Operator::LessEqual, "3", ""));
        assert!(passes(&length, "abc"));
        assert!(passes(&length, "东京都"));
        assert!(!passes(&length, "abcd"));
        assert!(!passes(&length, "1234"), "a number's length is its digits");
    }

    #[test]
    fn limits_may_be_cells_and_any_value_passes() {
        let mut rule = typed_rule(Allow::Whole, Operator::LessEqual, "$E$1", "");
        rule.ranges = vec![CellRange::parse("B2:B5").unwrap()];
        let mut data = SheetBuilder::new("数据", SheetKind::Worksheet);
        data.validations.push(rule);
        data.push(0, Cell::new(4, Value::Number(7.0)));
        let book = Workbook {
            sheets: vec![data.finish()],
            ..Workbook::default()
        };
        assert!(passes(&book, "7"));
        assert!(!passes(&book, "8"));
        // A limit that cannot be told lets everything through.
        let unknown =
            super::tests::book(typed_rule(Allow::Whole, Operator::Equal, "INDIRECT(1)", ""));
        assert!(passes(&unknown, "99"));
        let any = super::tests::book(typed_rule(Allow::Any, Operator::Between, "", ""));
        assert!(passes(&any, "whatever"));
    }

    /// A custom rule is whatever the engine says: here, whether the typed
    /// cell (B3) is above 5.
    struct Above5;

    impl ExprEngine for Above5 {
        fn evaluate(
            &mut self,
            wb: &Workbook,
            sheet: usize,
            formula: &str,
            at: CellRef,
        ) -> Option<Value> {
            assert_eq!(formula, "B3>5");
            match wb.sheets[sheet].cell(at)?.value {
                Value::Number(n) => Some(Value::Bool(n > 5.0)),
                _ => Some(Value::Bool(false)),
            }
        }
    }

    #[test]
    fn custom_rules_ask_the_engine_with_the_value_in_place() {
        let mut rule = typed_rule(Allow::Custom, Operator::Between, "B3>5", "");
        rule.ranges = vec![CellRange::parse("B3").unwrap()];
        let mut data = SheetBuilder::new("数据", SheetKind::Worksheet);
        data.validations.push(rule);
        data.push(2, Cell::new(1, Value::Number(9.0)));
        let book = Workbook {
            sheets: vec![data.finish()],
            ..Workbook::default()
        };
        let reading = Reading {
            order: format::DateOrder::Ymd,
            date1904: false,
            this_year: 2026,
        };
        let at = CellRef::parse("B3").unwrap();
        assert!(book.check_typed(0, at, "9", &reading, &mut Above5).is_ok());
        // Without an engine a custom rule cannot be told: it lets all pass.
        assert!(
            book.check_typed(0, at, "1", &reading, &mut NoEngine)
                .is_ok()
        );
        // The cell in the sheet says 9: an entry that is judged as 9.
        assert_eq!(
            book.invalid_cells(0, &mut Above5, 10),
            Vec::<CellRef>::new()
        );
    }

    #[test]
    fn invalid_cells_are_found_and_blanks_skipped() {
        let mut rule = typed_rule(Allow::Whole, Operator::Between, "1", "10");
        rule.ranges = vec![CellRange::parse("B1:B6").unwrap()];
        let mut data = SheetBuilder::new("数据", SheetKind::Worksheet);
        data.validations.push(rule);
        for (row, n) in [(0, 5.0), (1, 50.0), (2, 2.5), (4, 7.0)] {
            data.push(row, Cell::new(1, Value::Number(n)));
        }
        data.push(5, Cell::new(1, Value::Text("x".into())));
        let book = Workbook {
            sheets: vec![data.finish()],
            ..Workbook::default()
        };
        let found = book.invalid_cells(0, &mut NoEngine, 100);
        assert_eq!(
            found,
            [
                CellRef::parse("B2").unwrap(),
                CellRef::parse("B3").unwrap(),
                CellRef::parse("B6").unwrap()
            ]
        );
        assert_eq!(book.invalid_cells(0, &mut NoEngine, 2).len(), 2);
    }

    #[test]
    fn a_rule_that_only_says_something_has_no_arrow_and_checks_nothing() {
        let mut rule = typed_rule(Allow::Any, Operator::Between, "", "");
        rule.input_title = "提示".into();
        rule.input = "请输入".into();
        assert!(rule.has_input_message());
        rule.show_input = false;
        assert!(!rule.has_input_message());
        let book = book(rule);
        assert!(!book.sheets[0].has_dropdown(CellRef::parse("B3").unwrap()));
        assert!(passes(&book, "anything"));
    }
}
