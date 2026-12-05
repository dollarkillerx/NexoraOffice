//! The autofilter: a block of data with a header row whose columns can
//! show only some of their values, as Excel's filter buttons do.
//!
//! A row shows when, in every filtered column, the text its cell shows
//! (formatted, as on screen) is one of those picked, or the cell is empty
//! and empty cells are picked. Rows the filter hides are kept apart from
//! rows hidden by hand, so taking the filter away shows only its own.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use crate::address::{CellRange, CellRef};
use crate::cond::{Period, today_serial};
use crate::format::{date_parts, date_serial};
use crate::model::{Sheet, Value, Workbook};

/// An autofilter on a sheet.
#[derive(Clone, Debug, PartialEq)]
pub struct AutoFilter {
    /// The header row and the data below it.
    pub range: CellRange,
    /// The filtered columns (sheet column indices) and what they show.
    pub columns: BTreeMap<u32, Shown>,
    /// Columns filtered by a condition (Excel's Number Filters, Text
    /// Filters, Date Filters, Top 10 and above/below average). A column
    /// has a list of values or a condition, not both.
    pub rules: BTreeMap<u32, ColumnRule>,
    /// Columns the file filters some other way (colours, icons, date
    /// groups): kept as the file has them, not offered here.
    pub others: BTreeSet<u32>,
    /// The rows this filter hides.
    pub hidden: BTreeSet<u32>,
}

/// What a filtered column shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    /// The texts shown, as cells show them.
    pub values: BTreeSet<String>,
    /// Empty cells are shown.
    pub blanks: bool,
}

/// How a custom filter compares a cell with its value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterOp {
    Equal,
    NotEqual,
    Greater,
    GreaterEqual,
    Less,
    LessEqual,
}

impl FilterOp {
    /// The `operator` attribute of the file (Equal has none).
    pub fn name(self) -> Option<&'static str> {
        match self {
            FilterOp::Equal => None,
            FilterOp::NotEqual => Some("notEqual"),
            FilterOp::Greater => Some("greaterThan"),
            FilterOp::GreaterEqual => Some("greaterThanOrEqual"),
            FilterOp::Less => Some("lessThan"),
            FilterOp::LessEqual => Some("lessThanOrEqual"),
        }
    }

    pub fn parse(name: Option<&str>) -> Option<Self> {
        Some(match name {
            None | Some("equal") => FilterOp::Equal,
            Some("notEqual") => FilterOp::NotEqual,
            Some("greaterThan") => FilterOp::Greater,
            Some("greaterThanOrEqual") => FilterOp::GreaterEqual,
            Some("lessThan") => FilterOp::Less,
            Some("lessThanOrEqual") => FilterOp::LessEqual,
            _ => return None,
        })
    }
}

/// One comparison of a custom filter. `value` is as the file writes it: a
/// number, or text where `*` and `?` stand for any text and any character
/// (`~` takes them back), so that "begins with", "ends with" and
/// "contains" are `x*`, `*x` and `*x*`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Condition {
    pub op: FilterOp,
    pub value: String,
}

/// The dates a date filter stands for (`dynamicFilter`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateFilter {
    Today,
    Yesterday,
    Tomorrow,
    ThisWeek,
    LastWeek,
    NextWeek,
    ThisMonth,
    LastMonth,
    NextMonth,
    ThisQuarter,
    LastQuarter,
    NextQuarter,
    ThisYear,
    LastYear,
    NextYear,
    YearToDate,
}

impl DateFilter {
    pub const ALL: [DateFilter; 16] = [
        DateFilter::Today,
        DateFilter::Yesterday,
        DateFilter::Tomorrow,
        DateFilter::ThisWeek,
        DateFilter::LastWeek,
        DateFilter::NextWeek,
        DateFilter::ThisMonth,
        DateFilter::LastMonth,
        DateFilter::NextMonth,
        DateFilter::ThisQuarter,
        DateFilter::LastQuarter,
        DateFilter::NextQuarter,
        DateFilter::ThisYear,
        DateFilter::LastYear,
        DateFilter::NextYear,
        DateFilter::YearToDate,
    ];

    /// The `type` attribute of the file.
    pub fn name(self) -> &'static str {
        match self {
            DateFilter::Today => "today",
            DateFilter::Yesterday => "yesterday",
            DateFilter::Tomorrow => "tomorrow",
            DateFilter::ThisWeek => "thisWeek",
            DateFilter::LastWeek => "lastWeek",
            DateFilter::NextWeek => "nextWeek",
            DateFilter::ThisMonth => "thisMonth",
            DateFilter::LastMonth => "lastMonth",
            DateFilter::NextMonth => "nextMonth",
            DateFilter::ThisQuarter => "thisQuarter",
            DateFilter::LastQuarter => "lastQuarter",
            DateFilter::NextQuarter => "nextQuarter",
            DateFilter::ThisYear => "thisYear",
            DateFilter::LastYear => "lastYear",
            DateFilter::NextYear => "nextYear",
            DateFilter::YearToDate => "yearToDate",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|d| d.name() == name)
    }

    /// The first and last day (serial numbers) it stands for when today is
    /// `today`.
    pub fn days(self, today: f64, date1904: bool) -> (f64, f64) {
        let period = |p: Period| p.days(today, date1904);
        let quarter = |by: i64| -> (f64, f64) {
            let Some(parts) = date_parts(today, date1904) else {
                return (today, today);
            };
            let quarters = i64::from(parts[0]) * 4 + i64::from(parts[1] - 1) / 3 + by;
            let (year, first) = (
                quarters.div_euclid(4),
                (quarters.rem_euclid(4) * 3 + 1) as u32,
            );
            let first_day = date_serial(year, first, 1, date1904).unwrap_or(today);
            let (next_year, next_month) = if first + 3 > 12 {
                (year + 1, 1)
            } else {
                (year, first + 3)
            };
            let last_day =
                date_serial(next_year, next_month, 1, date1904).map_or(today, |n| n - 1.0);
            (first_day, last_day)
        };
        let year = |by: i64| -> (f64, f64) {
            let Some(parts) = date_parts(today, date1904) else {
                return (today, today);
            };
            let y = i64::from(parts[0]) + by;
            (
                date_serial(y, 1, 1, date1904).unwrap_or(today),
                date_serial(y, 12, 31, date1904).unwrap_or(today),
            )
        };
        match self {
            DateFilter::Today => period(Period::Today),
            DateFilter::Yesterday => period(Period::Yesterday),
            DateFilter::Tomorrow => period(Period::Tomorrow),
            DateFilter::ThisWeek => period(Period::ThisWeek),
            DateFilter::LastWeek => period(Period::LastWeek),
            DateFilter::NextWeek => period(Period::NextWeek),
            DateFilter::ThisMonth => period(Period::ThisMonth),
            DateFilter::LastMonth => period(Period::LastMonth),
            DateFilter::NextMonth => period(Period::NextMonth),
            DateFilter::ThisQuarter => quarter(0),
            DateFilter::LastQuarter => quarter(-1),
            DateFilter::NextQuarter => quarter(1),
            DateFilter::ThisYear => year(0),
            DateFilter::LastYear => year(-1),
            DateFilter::NextYear => year(1),
            DateFilter::YearToDate => (year(0).0, today),
        }
    }
}

/// How a column is filtered by a condition.
#[derive(Clone, Debug, PartialEq)]
pub enum ColumnRule {
    /// One or two comparisons, joined by "and" or "or".
    Custom {
        first: Condition,
        second: Option<(bool, Condition)>,
    },
    /// The highest or lowest values: that many, or that percent of them.
    Top {
        top: bool,
        percent: bool,
        count: f64,
    },
    /// Numbers above or below the column's average.
    Average {
        above: bool,
    },
    Dates(DateFilter),
}

impl AutoFilter {
    /// A filter on a block, nothing filtered yet.
    pub fn new(range: CellRange) -> Self {
        Self {
            range,
            columns: BTreeMap::new(),
            rules: BTreeMap::new(),
            others: BTreeSet::new(),
            hidden: BTreeSet::new(),
        }
    }

    /// Whether a column is filtered, its own way or the file's.
    pub fn filters(&self, col: u32) -> bool {
        self.columns.contains_key(&col)
            || self.rules.contains_key(&col)
            || self.others.contains(&col)
    }

    /// The rows under the header.
    pub fn data_rows(&self) -> std::ops::RangeInclusive<u32> {
        self.range.first.row + 1..=self.range.last.row
    }
}

/// Whether `text` matches `pattern` as a custom filter's value does:
/// `*` for any text, `?` for any one character, `~` taking the next one
/// literally; letter case does not count.
pub fn wildcard_match(pattern: &str, text: &str) -> bool {
    #[derive(Clone, Copy, PartialEq)]
    enum Part {
        Star,
        Any,
        Char(char),
    }
    let mut parts = Vec::new();
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        parts.push(match c {
            '*' => Part::Star,
            '?' => Part::Any,
            '~' => match chars.next() {
                Some(next) => Part::Char(next),
                None => Part::Char('~'),
            },
            c => Part::Char(c),
        });
    }
    let text: Vec<char> = text.chars().collect();
    let lower = |c: char| c.to_lowercase().next().unwrap_or(c);
    // Greedy matching with one backtrack point.
    let (mut p, mut t) = (0usize, 0usize);
    let mut back: Option<(usize, usize)> = None;
    while t < text.len() {
        match parts.get(p) {
            Some(Part::Star) => {
                back = Some((p, t));
                p += 1;
            }
            Some(Part::Any) => {
                p += 1;
                t += 1;
            }
            Some(Part::Char(c)) if lower(*c) == lower(text[t]) => {
                p += 1;
                t += 1;
            }
            _ => match back {
                Some((bp, bt)) => {
                    back = Some((bp, bt + 1));
                    p = bp + 1;
                    t = bt + 1;
                }
                None => return false,
            },
        }
    }
    parts[p.min(parts.len())..]
        .iter()
        .all(|part| *part == Part::Star)
}

fn has_wildcard(value: &str) -> bool {
    value.contains(['*', '?', '~'])
}

impl Condition {
    /// Whether a cell passes: numbers by value when the condition's value is
    /// a number, otherwise the text the cell shows, wildcards counting.
    fn holds(&self, value: &Value, shown: &str) -> bool {
        let wanted = self.value.trim();
        if let Ok(w) = wanted.parse::<f64>() {
            return match value {
                Value::Number(n) => {
                    Self::judge(self.op, n.partial_cmp(&w).unwrap_or(Ordering::Equal))
                }
                // Text, empty cells and the rest are not numbers: they
                // differ from any, and are neither above nor below.
                _ => self.op == FilterOp::NotEqual,
            };
        }
        if matches!(self.op, FilterOp::Equal | FilterOp::NotEqual) && has_wildcard(wanted) {
            return wildcard_match(wanted, shown) == (self.op == FilterOp::Equal);
        }
        Self::judge(self.op, shown.to_lowercase().cmp(&wanted.to_lowercase()))
    }

    fn judge(op: FilterOp, order: Ordering) -> bool {
        match op {
            FilterOp::Equal => order == Ordering::Equal,
            FilterOp::NotEqual => order != Ordering::Equal,
            FilterOp::Greater => order == Ordering::Greater,
            FilterOp::GreaterEqual => order != Ordering::Less,
            FilterOp::Less => order == Ordering::Less,
            FilterOp::LessEqual => order != Ordering::Greater,
        }
    }
}

/// A rule with what it needs from the whole column worked out.
enum Ready<'a> {
    Custom(&'a ColumnRule),
    /// Numbers pass when they are on the right side of the limit.
    Threshold {
        limit: Option<f64>,
        above: bool,
    },
    Days(f64, f64),
}

impl Workbook {
    /// What a cell shows, for filtering: its formatted text; empty for none.
    fn shown_text(&self, sheet: &Sheet, at: CellRef) -> String {
        sheet
            .cell(at)
            .and_then(|cell| self.display(cell))
            .map(|display| display.text)
            .unwrap_or_default()
    }

    /// The different texts a column of a filter's data has, in order, and
    /// whether it has empty cells: what its list offers.
    pub fn filter_values(
        &self,
        sheet: usize,
        filter: &AutoFilter,
        col: u32,
    ) -> (Vec<String>, bool) {
        let Some(sheet) = self.sheets.get(sheet) else {
            return (Vec::new(), false);
        };
        let mut values = BTreeSet::new();
        let mut blanks = false;
        for row in filter.data_rows() {
            let text = self.shown_text(sheet, CellRef::new(row, col));
            if text.is_empty() {
                blanks = true;
            } else {
                values.insert(text);
            }
        }
        (values.into_iter().collect(), blanks)
    }

    /// The numbers of a column of a filter's data.
    fn column_numbers(&self, sheet: &Sheet, filter: &AutoFilter, col: u32) -> Vec<f64> {
        filter
            .data_rows()
            .filter_map(|row| match sheet.cell(CellRef::new(row, col))?.value {
                Value::Number(n) if n.is_finite() => Some(n),
                _ => None,
            })
            .collect()
    }

    /// The rows of a filter's data that its columns hide now (date filters
    /// measured against today).
    pub fn filtered_out(&self, sheet: usize, filter: &AutoFilter) -> BTreeSet<u32> {
        self.filtered_out_on(sheet, filter, today_serial(self.date1904))
    }

    /// As [`filtered_out`](Self::filtered_out), with the day date filters
    /// count from: a serial number.
    pub fn filtered_out_on(&self, sheet: usize, filter: &AutoFilter, today: f64) -> BTreeSet<u32> {
        let Some(target) = self.sheets.get(sheet) else {
            return BTreeSet::new();
        };
        // What a rule needs from its whole column is worked out once.
        let ready: Vec<(u32, Ready)> = filter
            .rules
            .iter()
            .map(|(&col, rule)| {
                let ready = match rule {
                    ColumnRule::Custom { .. } => Ready::Custom(rule),
                    ColumnRule::Top {
                        top,
                        percent,
                        count,
                    } => {
                        let mut numbers = self.column_numbers(target, filter, col);
                        numbers.sort_by(f64::total_cmp);
                        let len = numbers.len();
                        let wanted = if *percent {
                            (len as f64 * count / 100.0).floor() as usize
                        } else {
                            count.floor() as usize
                        }
                        .max(1)
                        .min(len);
                        let limit = (len > 0).then(|| {
                            if *top {
                                numbers[len - wanted]
                            } else {
                                numbers[wanted - 1]
                            }
                        });
                        Ready::Threshold { limit, above: *top }
                    }
                    ColumnRule::Average { above } => {
                        let numbers = self.column_numbers(target, filter, col);
                        let limit = (!numbers.is_empty())
                            .then(|| numbers.iter().sum::<f64>() / numbers.len() as f64);
                        Ready::Threshold {
                            limit,
                            above: *above,
                        }
                    }
                    ColumnRule::Dates(kind) => {
                        let (first, last) = kind.days(today.floor(), self.date1904);
                        Ready::Days(first, last)
                    }
                };
                (col, ready)
            })
            .collect();
        filter
            .data_rows()
            .filter(|&row| {
                let by_list = filter.columns.iter().any(|(&col, shown)| {
                    let text = self.shown_text(target, CellRef::new(row, col));
                    if text.is_empty() {
                        !shown.blanks
                    } else {
                        !shown.values.contains(&text)
                    }
                });
                by_list
                    || ready.iter().any(|(col, ready)| {
                        let at = CellRef::new(row, *col);
                        !self.passes(target, at, ready)
                    })
            })
            .collect()
    }

    fn passes(&self, sheet: &Sheet, at: CellRef, ready: &Ready<'_>) -> bool {
        let value = sheet.cell(at).map_or(Value::Empty, |c| c.value.clone());
        match ready {
            Ready::Threshold { limit, above } => match (&value, limit) {
                (Value::Number(n), Some(limit)) => {
                    if *above {
                        n >= limit
                    } else {
                        n <= limit
                    }
                }
                _ => false,
            },
            Ready::Days(first, last) => {
                matches!(&value, Value::Number(n) if (*first..*last + 1.0).contains(&n.floor()))
            }
            Ready::Custom(ColumnRule::Custom { first, second }) => {
                let shown = self.shown_text(sheet, at);
                let one = first.holds(&value, &shown);
                match second {
                    None => one,
                    Some((true, second)) => one && second.holds(&value, &shown),
                    Some((false, second)) => one || second.holds(&value, &shown),
                }
            }
            Ready::Custom(_) => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Cell, SheetBuilder, SheetKind, Value};
    use std::sync::Arc;

    #[test]
    fn rows_show_when_every_filtered_column_picks_them() {
        let mut sheet = SheetBuilder::new("表", SheetKind::Worksheet);
        let rows = [
            ("城市", "区"),
            ("东京", "A"),
            ("大阪", "B"),
            ("东京", ""),
            ("札幌", "A"),
        ];
        for (r, (city, area)) in rows.iter().enumerate() {
            sheet.push(r as u32, Cell::new(0, Value::Text(Arc::from(*city))));
            if !area.is_empty() {
                sheet.push(r as u32, Cell::new(1, Value::Text(Arc::from(*area))));
            }
        }
        let book = Workbook {
            sheets: vec![sheet.finish()],
            ..Workbook::default()
        };
        let mut filter = AutoFilter::new(CellRange::parse("A1:B5").unwrap());
        let (values, blanks) = book.filter_values(0, &filter, 1);
        assert_eq!(values, ["A", "B"]);
        assert!(blanks);
        assert!(book.filtered_out(0, &filter).is_empty());
        filter.columns.insert(
            0,
            Shown {
                values: ["东京".to_owned()].into(),
                blanks: false,
            },
        );
        assert_eq!(book.filtered_out(0, &filter), [2, 4].into());
        filter.columns.insert(
            1,
            Shown {
                values: ["A".to_owned()].into(),
                blanks: false,
            },
        );
        assert_eq!(book.filtered_out(0, &filter), [2, 3, 4].into());
    }

    fn numbers_book(values: &[(&str, f64)]) -> Workbook {
        let mut sheet = SheetBuilder::new("表", SheetKind::Worksheet);
        sheet.push(0, Cell::new(0, Value::Text(Arc::from("名"))));
        sheet.push(0, Cell::new(1, Value::Text(Arc::from("数"))));
        for (r, (name, n)) in values.iter().enumerate() {
            sheet.push(r as u32 + 1, Cell::new(0, Value::Text(Arc::from(*name))));
            sheet.push(r as u32 + 1, Cell::new(1, Value::Number(*n)));
        }
        Workbook {
            sheets: vec![sheet.finish()],
            ..Workbook::default()
        }
    }

    fn filter_on(rows: usize, col: u32, rule: ColumnRule) -> AutoFilter {
        let mut filter = AutoFilter::new(CellRange::parse(&format!("A1:B{}", rows + 1)).unwrap());
        filter.rules.insert(col, rule);
        filter
    }

    fn cond(op: FilterOp, value: &str) -> Condition {
        Condition {
            op,
            value: value.to_owned(),
        }
    }

    #[test]
    fn number_conditions_with_and_or() {
        let book = numbers_book(&[("a", 1.0), ("b", 5.0), ("c", 9.0), ("d", 12.0)]);
        let rule = |first, second| ColumnRule::Custom { first, second };
        // Greater than 4.
        let f = filter_on(4, 1, rule(cond(FilterOp::Greater, "4"), None));
        assert_eq!(book.filtered_out(0, &f), [1].into());
        // Greater than 4 and less than 10.
        let f = filter_on(
            4,
            1,
            rule(
                cond(FilterOp::Greater, "4"),
                Some((true, cond(FilterOp::Less, "10"))),
            ),
        );
        assert_eq!(book.filtered_out(0, &f), [1, 4].into());
        // Less than 2 or greater than 10.
        let f = filter_on(
            4,
            1,
            rule(
                cond(FilterOp::Less, "2"),
                Some((false, cond(FilterOp::Greater, "10"))),
            ),
        );
        assert_eq!(book.filtered_out(0, &f), [2, 3].into());
        // Not equal 5, and equal to nothing numeric on text cells.
        let f = filter_on(4, 1, rule(cond(FilterOp::NotEqual, "5"), None));
        assert_eq!(book.filtered_out(0, &f), [2].into());
        let f = filter_on(4, 0, rule(cond(FilterOp::GreaterEqual, "5"), None));
        assert_eq!(book.filtered_out(0, &f), [1, 2, 3, 4].into());
    }

    #[test]
    fn text_conditions_use_wildcards() {
        let book = numbers_book(&[
            ("东京都", 1.0),
            ("Osaka", 2.0),
            ("大阪府", 3.0),
            ("osaka2", 4.0),
        ]);
        let text = |op, v: &str| {
            filter_on(
                4,
                0,
                ColumnRule::Custom {
                    first: cond(op, v),
                    second: None,
                },
            )
        };
        // Begins with.
        assert_eq!(
            book.filtered_out(0, &text(FilterOp::Equal, "osaka*")),
            [1, 3].into()
        );
        // Ends with.
        assert_eq!(
            book.filtered_out(0, &text(FilterOp::Equal, "*府")),
            [1, 2, 4].into()
        );
        // Contains, and does not contain.
        assert_eq!(
            book.filtered_out(0, &text(FilterOp::Equal, "*阪*")),
            [1, 2, 4].into()
        );
        assert_eq!(
            book.filtered_out(0, &text(FilterOp::NotEqual, "*阪*")),
            [3].into()
        );
        // Equals, without regard to case.
        assert_eq!(
            book.filtered_out(0, &text(FilterOp::Equal, "OSAKA")),
            [1, 3, 4].into()
        );
        assert!(wildcard_match("a?c*", "ABCdef"));
        assert!(wildcard_match("a~*b", "a*b"));
        assert!(!wildcard_match("a~*b", "axb"));
        assert!(wildcard_match("*", ""));
    }

    #[test]
    fn top_ten_and_averages() {
        let book = numbers_book(&[("a", 1.0), ("b", 5.0), ("c", 9.0), ("d", 12.0), ("e", 5.0)]);
        let top = |top, percent, count| ColumnRule::Top {
            top,
            percent,
            count,
        };
        // The top two: 12 and 9.
        assert_eq!(
            book.filtered_out(0, &filter_on(5, 1, top(true, false, 2.0))),
            [1, 2, 5].into()
        );
        // The bottom two: 1 and 5 (and the other 5, a tie).
        assert_eq!(
            book.filtered_out(0, &filter_on(5, 1, top(false, false, 2.0))),
            [3, 4].into()
        );
        // The top 40 percent of five values is two of them.
        assert_eq!(
            book.filtered_out(0, &filter_on(5, 1, top(true, true, 40.0))),
            [1, 2, 5].into()
        );
        // Never less than one.
        assert_eq!(
            book.filtered_out(0, &filter_on(5, 1, top(true, true, 1.0))),
            [1, 2, 3, 5].into()
        );
        // The average is 6.4.
        let above = ColumnRule::Average { above: true };
        assert_eq!(
            book.filtered_out(0, &filter_on(5, 1, above)),
            [1, 2, 5].into()
        );
        let below = ColumnRule::Average { above: false };
        assert_eq!(book.filtered_out(0, &filter_on(5, 1, below)), [3, 4].into());
    }

    #[test]
    fn date_filters_and_lists_combine() {
        let today = date_serial(2026, 12, 5, false).unwrap();
        let book = numbers_book(&[
            ("a", today),
            ("b", today - 1.0),
            ("c", today - 40.0),
            ("d", today + 3.0),
        ]);
        let dates = |kind| filter_on(4, 1, ColumnRule::Dates(kind));
        assert_eq!(
            book.filtered_out_on(0, &dates(DateFilter::Today), today),
            [2, 3, 4].into()
        );
        assert_eq!(
            book.filtered_out_on(0, &dates(DateFilter::Yesterday), today),
            [1, 3, 4].into()
        );
        assert_eq!(
            book.filtered_out_on(0, &dates(DateFilter::ThisMonth), today),
            [3].into()
        );
        assert_eq!(
            book.filtered_out_on(0, &dates(DateFilter::ThisYear), today),
            [].into()
        );
        // 26 October is still in the quarter of 5 December.
        assert_eq!(
            book.filtered_out_on(0, &dates(DateFilter::ThisQuarter), today),
            [].into()
        );
        assert_eq!(
            book.filtered_out_on(0, &dates(DateFilter::LastQuarter), today),
            [1, 2, 3, 4].into()
        );
        assert_eq!(
            book.filtered_out_on(0, &dates(DateFilter::YearToDate), today),
            [4].into()
        );
        // A condition on one column and a list on another both apply.
        let mut f = dates(DateFilter::ThisMonth);
        f.columns.insert(
            0,
            Shown {
                values: ["a".to_owned(), "c".to_owned()].into(),
                blanks: false,
            },
        );
        assert_eq!(book.filtered_out_on(0, &f, today), [2, 3, 4].into());
        assert!(f.filters(0) && f.filters(1) && !f.filters(2));
    }
}
