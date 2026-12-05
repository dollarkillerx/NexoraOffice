//! Making and changing conditional-format rules, as Excel's Conditional
//! Formatting menu and its Manage Rules dialog do.
//!
//! The functions work on a sheet's list of [`CondFormat`]s and say whether
//! anything changed; the caller keeps the list from before for undo. A new
//! rule gets priority 1 and every rule that was there moves one down, as in
//! Excel. Rules that carry the file's own text ([`Rule::is_pinned`]) can be
//! deleted, moved in priority and given other ranges, never edited.

use std::sync::Arc;

use crate::address::{CellRange, CellRef};
use crate::cond::{
    Cfvo, CfvoKind, Compare, CondFormat, Dxf, IconFamily, IconSet, Kind, MAX_STEPS, Period, Rule,
    TextTest,
};
use crate::model::Sheet;
use crate::style::{Borders, Line, LineStyle, Rgba};

/// Most rules a sheet keeps; adding more is refused.
pub const MAX_RULES: usize = 5_000;

/// The looks Excel's rule dialogs offer for the cells that pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    LightRedFillDarkRedText,
    YellowFillDarkYellowText,
    GreenFillDarkGreenText,
    LightRedFill,
    RedText,
    RedBorder,
}

impl Preset {
    pub const ALL: [Preset; 6] = [
        Preset::LightRedFillDarkRedText,
        Preset::YellowFillDarkYellowText,
        Preset::GreenFillDarkGreenText,
        Preset::LightRedFill,
        Preset::RedText,
        Preset::RedBorder,
    ];

    /// What the preset changes in a cell's look.
    pub fn dxf(self) -> Dxf {
        let colors = |fill: Option<Rgba>, font: Option<Rgba>| Dxf {
            fill,
            font_color: font,
            ..Dxf::default()
        };
        match self {
            Preset::LightRedFillDarkRedText => colors(Some(rgb(0xFFC7CE)), Some(rgb(0x9C0006))),
            Preset::YellowFillDarkYellowText => colors(Some(rgb(0xFFEB9C)), Some(rgb(0x9C5700))),
            Preset::GreenFillDarkGreenText => colors(Some(rgb(0xC6EFCE)), Some(rgb(0x006100))),
            Preset::LightRedFill => colors(Some(rgb(0xFFC7CE)), None),
            Preset::RedText => colors(None, Some(rgb(0x9C0006))),
            Preset::RedBorder => {
                let line = Some(Line {
                    style: LineStyle::Thin,
                    color: Some(rgb(0x9C0006)),
                });
                Dxf {
                    borders: Borders {
                        left: line,
                        right: line,
                        top: line,
                        bottom: line,
                    },
                    ..Dxf::default()
                }
            }
        }
    }
}

/// A colour from `0xRRGGBB`.
pub fn rgb(value: u32) -> Rgba {
    [(value >> 16) as u8, (value >> 8) as u8, value as u8, 0xff]
}

/// The six data bar colours of Excel's menu.
pub const BAR_COLORS: [u32; 6] = [0x638EC6, 0x63C384, 0xFF555A, 0xFFB628, 0x008AEF, 0xD6007B];

/// A data bar of one of the menu's colours (the lowest to the highest
/// value).
pub fn data_bar(color: Rgba) -> Kind {
    Kind::DataBar {
        min: cfvo(CfvoKind::Min, ""),
        max: cfvo(CfvoKind::Max, ""),
        color,
        min_length: 10,
        max_length: 90,
        show_value: true,
    }
}

fn cfvo(kind: CfvoKind, value: &str) -> Cfvo {
    Cfvo {
        kind,
        value: value.to_owned(),
        gte: true,
    }
}

/// One of Excel's colour scales: the colours from the lowest value up, the
/// middle one (at the 50th percentile) optional.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScalePreset {
    pub low: u32,
    pub middle: Option<u32>,
    pub high: u32,
}

const GREEN: u32 = 0x63BE7B;
const YELLOW: u32 = 0xFFEB84;
const RED: u32 = 0xF8696B;
const WHITE: u32 = 0xFCFCFF;
const BLUE: u32 = 0x5A8AC6;

/// The twelve colour scales of the menu, in its order: named from the
/// highest value down, as Excel does ("Green - Yellow - Red": the highest
/// is green).
pub const SCALES: [ScalePreset; 12] = [
    ScalePreset {
        low: RED,
        middle: Some(YELLOW),
        high: GREEN,
    },
    ScalePreset {
        low: GREEN,
        middle: Some(YELLOW),
        high: RED,
    },
    ScalePreset {
        low: RED,
        middle: Some(WHITE),
        high: GREEN,
    },
    ScalePreset {
        low: GREEN,
        middle: Some(WHITE),
        high: RED,
    },
    ScalePreset {
        low: RED,
        middle: Some(WHITE),
        high: BLUE,
    },
    ScalePreset {
        low: BLUE,
        middle: Some(WHITE),
        high: RED,
    },
    ScalePreset {
        low: WHITE,
        middle: None,
        high: RED,
    },
    ScalePreset {
        low: RED,
        middle: None,
        high: WHITE,
    },
    ScalePreset {
        low: WHITE,
        middle: None,
        high: GREEN,
    },
    ScalePreset {
        low: GREEN,
        middle: None,
        high: WHITE,
    },
    ScalePreset {
        low: 0xFFEF9C,
        middle: None,
        high: GREEN,
    },
    ScalePreset {
        low: GREEN,
        middle: None,
        high: 0xFFEF9C,
    },
];

impl ScalePreset {
    pub fn kind(self) -> Kind {
        let mut stops = vec![(cfvo(CfvoKind::Min, ""), rgb(self.low))];
        if let Some(middle) = self.middle {
            stops.push((cfvo(CfvoKind::Percentile, "50"), rgb(middle)));
        }
        stops.push((cfvo(CfvoKind::Max, ""), rgb(self.high)));
        Kind::ColorScale(stops)
    }
}

/// The icon sets of the menu: family and number of icons, in its order
/// (directional, shapes, indicators, ratings).
pub const ICON_SETS: [IconSet; 20] = [
    IconSet {
        family: IconFamily::Arrows,
        count: 3,
    },
    IconSet {
        family: IconFamily::ArrowsGray,
        count: 3,
    },
    IconSet {
        family: IconFamily::Triangles,
        count: 3,
    },
    IconSet {
        family: IconFamily::ArrowsGray,
        count: 4,
    },
    IconSet {
        family: IconFamily::Arrows,
        count: 4,
    },
    IconSet {
        family: IconFamily::Arrows,
        count: 5,
    },
    IconSet {
        family: IconFamily::ArrowsGray,
        count: 5,
    },
    IconSet {
        family: IconFamily::TrafficLights,
        count: 3,
    },
    IconSet {
        family: IconFamily::TrafficLightsRimmed,
        count: 3,
    },
    IconSet {
        family: IconFamily::Signs,
        count: 3,
    },
    IconSet {
        family: IconFamily::TrafficLights,
        count: 4,
    },
    IconSet {
        family: IconFamily::RedToBlack,
        count: 4,
    },
    IconSet {
        family: IconFamily::Symbols,
        count: 3,
    },
    IconSet {
        family: IconFamily::SymbolsPlain,
        count: 3,
    },
    IconSet {
        family: IconFamily::Flags,
        count: 3,
    },
    IconSet {
        family: IconFamily::Stars,
        count: 3,
    },
    IconSet {
        family: IconFamily::Rating,
        count: 5,
    },
    IconSet {
        family: IconFamily::Quarters,
        count: 5,
    },
    IconSet {
        family: IconFamily::Boxes,
        count: 5,
    },
    IconSet {
        family: IconFamily::Rating,
        count: 4,
    },
];

/// An icon set rule with the steps Excel gives it: equal shares of the
/// range (0, 33, 67 percent for three icons, and so on).
pub fn icon_set(set: IconSet) -> Kind {
    let count = usize::from(set.count).min(MAX_STEPS);
    let steps = (0..count)
        .map(|i| cfvo(CfvoKind::Percent, &(i * 100 / count).to_string()))
        .collect::<Vec<_>>();
    // Excel's own steps for three icons are 0, 33 and 67.
    let steps = if count == 3 {
        vec![
            cfvo(CfvoKind::Percent, "0"),
            cfvo(CfvoKind::Percent, "33"),
            cfvo(CfvoKind::Percent, "67"),
        ]
    } else {
        steps
    };
    Kind::IconSet {
        set,
        steps,
        reverse: false,
        show_value: true,
    }
}

impl IconSet {
    /// The `iconSet` attribute of the file: `3Arrows`, `5Quarters`.
    pub fn name(self) -> String {
        let family = match self.family {
            IconFamily::Arrows => "Arrows",
            IconFamily::ArrowsGray => "ArrowsGray",
            IconFamily::TrafficLights => "TrafficLights1",
            IconFamily::TrafficLightsRimmed => "TrafficLights2",
            IconFamily::RedToBlack => "RedToBlack",
            IconFamily::Signs => "Signs",
            IconFamily::Symbols => "Symbols",
            IconFamily::SymbolsPlain => "Symbols2",
            IconFamily::Flags => "Flags",
            IconFamily::Stars => "Stars",
            IconFamily::Triangles => "Triangles",
            IconFamily::Quarters => "Quarters",
            IconFamily::Boxes => "Boxes",
            IconFamily::Rating => "Rating",
        };
        format!("{}{}", self.count, family)
    }
}

impl Rule {
    /// Give the rule a priority, in the text it keeps from the file too.
    pub fn set_priority(&mut self, priority: i32) {
        self.priority = priority;
        if let Some(raw) = &self.raw {
            self.raw = Some(Arc::from(set_raw_attribute(
                raw,
                "priority",
                Some(&priority.to_string()),
            )));
        }
    }
}

// --- What a person types as a value ---

/// A value typed into a rule's dialog as the formula the file keeps: a
/// number as it is, text in quotes, a formula or reference after `=`
/// without the sign. `None` for an empty entry.
pub fn operand_formula(text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    if let Some(formula) = text.strip_prefix('=') {
        let formula = formula.trim();
        return (!formula.is_empty()).then(|| formula.to_owned());
    }
    if text.parse::<f64>().is_ok_and(f64::is_finite) {
        return Some(text.to_owned());
    }
    Some(format!("\"{}\"", text.replace('"', "\"\"")))
}

/// What [`operand_formula`] was made from, as the dialog shows it.
pub fn operand_text(formula: &str) -> String {
    let formula = formula.trim();
    if let Some(inner) = formula
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        && !inner.replace("\"\"", "").contains('"')
    {
        return inner.replace("\"\"", "\"");
    }
    if formula.parse::<f64>().is_ok() {
        return formula.to_owned();
    }
    format!("={formula}")
}

// --- The rules of the Highlight Cells and Top/Bottom menus ---

/// A rule of the Highlight Cells menu, with its values as typed.
#[derive(Clone, Debug, PartialEq)]
pub enum Highlight {
    Compare(Compare, String, Option<String>),
    Text(String),
    Dates(Period),
    Duplicates { unique: bool },
}

impl Highlight {
    /// The rule it makes, `None` when a value is missing.
    pub fn kind(&self) -> Option<Kind> {
        Some(match self {
            Highlight::Compare(op, first, second) => Kind::CellIs {
                op: *op,
                first: Arc::from(operand_formula(first)?),
                second: match op {
                    Compare::Between | Compare::NotBetween => {
                        Some(Arc::from(operand_formula(second.as_deref()?)?))
                    }
                    _ => None,
                },
            },
            Highlight::Text(text) => {
                if text.is_empty() {
                    return None;
                }
                Kind::Text {
                    test: TextTest::Contains,
                    text: Arc::from(text.as_str()),
                }
            }
            Highlight::Dates(period) => Kind::TimePeriod(*period),
            Highlight::Duplicates { unique } => Kind::Duplicates { unique: *unique },
        })
    }
}

/// A rule of the Top/Bottom menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ranking {
    Top(u32),
    TopPercent(u32),
    Bottom(u32),
    BottomPercent(u32),
    Above,
    Below,
}

impl Ranking {
    pub fn kind(self) -> Kind {
        match self {
            Ranking::Top(rank) => Kind::Top {
                rank,
                percent: false,
                bottom: false,
            },
            Ranking::TopPercent(rank) => Kind::Top {
                rank,
                percent: true,
                bottom: false,
            },
            Ranking::Bottom(rank) => Kind::Top {
                rank,
                percent: false,
                bottom: true,
            },
            Ranking::BottomPercent(rank) => Kind::Top {
                rank,
                percent: true,
                bottom: true,
            },
            Ranking::Above => Kind::Average {
                above: true,
                equal: false,
                std_dev: 0,
            },
            Ranking::Below => Kind::Average {
                above: false,
                equal: false,
                std_dev: 0,
            },
        }
    }
}

// --- Changing a sheet's rules ---

/// Where a rule is: its block in the sheet's list and its place in the
/// block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RuleId {
    pub block: usize,
    pub rule: usize,
}

/// A rule as the Manage Rules list shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct RuleInfo {
    pub id: RuleId,
    pub ranges: Vec<CellRange>,
    pub rule: Rule,
}

/// Why the rules cannot be changed that way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CondRefusal {
    /// The sheet holds as many rules as it may.
    TooMany,
    /// No such rule.
    Missing,
    /// The rule has the file's own text and is not edited.
    Pinned,
    /// A range with no cells.
    NoRange,
}

impl Sheet {
    /// All rules, from the highest priority down (rules of one priority in
    /// file order), and the ranges each applies to.
    pub fn cond_rules(&self) -> Vec<RuleInfo> {
        let mut list: Vec<RuleInfo> = self
            .cond_formats
            .iter()
            .enumerate()
            .flat_map(|(block, format)| {
                format
                    .rules
                    .iter()
                    .enumerate()
                    .map(move |(rule, r)| RuleInfo {
                        id: RuleId { block, rule },
                        ranges: format.ranges.clone(),
                        rule: r.clone(),
                    })
            })
            .collect();
        list.sort_by_key(|info| info.rule.priority);
        list
    }

    /// How many rules the sheet has.
    pub fn cond_rule_count(&self) -> usize {
        self.cond_formats.iter().map(|f| f.rules.len()).sum()
    }

    /// Put a new rule on `ranges` at the top of the priorities.
    pub fn add_cond_rule(
        &mut self,
        ranges: Vec<CellRange>,
        mut rule: Rule,
    ) -> Result<(), CondRefusal> {
        if ranges.is_empty() {
            return Err(CondRefusal::NoRange);
        }
        if self.cond_rule_count() >= MAX_RULES {
            return Err(CondRefusal::TooMany);
        }
        for format in &mut self.cond_formats {
            for other in &mut format.rules {
                other.set_priority(other.priority.saturating_add(1));
            }
        }
        rule.set_priority(1);
        self.cond_formats.push(CondFormat {
            ranges,
            rules: vec![rule],
        });
        Ok(())
    }

    /// Take the selection away from the rules' ranges; a rule left with no
    /// cells goes. Whether anything changed.
    pub fn clear_cond(&mut self, selection: &[CellRange]) -> bool {
        let mut changed = false;
        let mut kept = Vec::with_capacity(self.cond_formats.len());
        for mut format in std::mem::take(&mut self.cond_formats) {
            if format
                .ranges
                .iter()
                .any(|r| selection.iter().any(|s| s.intersects(r)))
            {
                changed = true;
                let mut ranges = std::mem::take(&mut format.ranges);
                for cut in selection {
                    ranges = ranges
                        .into_iter()
                        .flat_map(|range| subtract(range, *cut))
                        .collect();
                }
                if ranges.is_empty() {
                    continue;
                }
                format.ranges = ranges;
            }
            kept.push(format);
        }
        self.cond_formats = kept;
        changed
    }

    /// Delete every rule of the sheet. Whether there were any.
    pub fn clear_all_cond(&mut self) -> bool {
        !std::mem::take(&mut self.cond_formats).is_empty()
    }

    fn rule_mut(&mut self, id: RuleId) -> Option<&mut Rule> {
        self.cond_formats
            .get_mut(id.block)
            .and_then(|f| f.rules.get_mut(id.rule))
    }

    /// Delete one rule; its block goes when it was the block's last.
    pub fn delete_cond_rule(&mut self, id: RuleId) -> Result<(), CondRefusal> {
        let format = self
            .cond_formats
            .get_mut(id.block)
            .ok_or(CondRefusal::Missing)?;
        if id.rule >= format.rules.len() {
            return Err(CondRefusal::Missing);
        }
        format.rules.remove(id.rule);
        if format.rules.is_empty() {
            self.cond_formats.remove(id.block);
        }
        Ok(())
    }

    /// Give a rule the priority above (`up`) or below its neighbour's. The
    /// priorities are numbered 1, 2, 3 ... from the top first, so that
    /// each is its own. `false` when the rule is already first or last.
    pub fn move_cond_rule(&mut self, id: RuleId, up: bool) -> bool {
        let order: Vec<RuleId> = self.cond_rules().into_iter().map(|i| i.id).collect();
        let Some(at) = order.iter().position(|o| *o == id) else {
            return false;
        };
        let other = if up {
            if at == 0 {
                return false;
            }
            at - 1
        } else {
            if at + 1 >= order.len() {
                return false;
            }
            at + 1
        };
        let mut order = order;
        order.swap(at, other);
        for (number, id) in order.into_iter().enumerate() {
            if let Some(rule) = self.rule_mut(id) {
                rule.set_priority(number as i32 + 1);
            }
        }
        true
    }

    /// Change the cells a rule applies to. A block holding other rules is
    /// split, so that only this one moves.
    pub fn set_cond_ranges(
        &mut self,
        id: RuleId,
        ranges: Vec<CellRange>,
    ) -> Result<(), CondRefusal> {
        if ranges.is_empty() {
            return Err(CondRefusal::NoRange);
        }
        let format = self
            .cond_formats
            .get_mut(id.block)
            .ok_or(CondRefusal::Missing)?;
        if id.rule >= format.rules.len() {
            return Err(CondRefusal::Missing);
        }
        if format.rules.len() == 1 {
            format.ranges = ranges;
        } else {
            let rule = format.rules.remove(id.rule);
            self.cond_formats.push(CondFormat {
                ranges,
                rules: vec![rule],
            });
        }
        Ok(())
    }

    /// Put another rule in place of one (the Edit Rule dialog), keeping its
    /// priority. A pinned rule is refused.
    pub fn replace_cond_rule(&mut self, id: RuleId, mut rule: Rule) -> Result<(), CondRefusal> {
        let old = self.rule_mut(id).ok_or(CondRefusal::Missing)?;
        if old.is_pinned() {
            return Err(CondRefusal::Pinned);
        }
        let priority = old.priority;
        rule.set_priority(priority);
        *old = rule;
        Ok(())
    }

    /// Switch "stop if true" of a rule.
    pub fn set_cond_stop(&mut self, id: RuleId, stop: bool) -> Result<(), CondRefusal> {
        let rule = self.rule_mut(id).ok_or(CondRefusal::Missing)?;
        rule.stop_if_true = stop;
        if let Some(raw) = &rule.raw {
            rule.raw = Some(Arc::from(set_raw_attribute(
                raw,
                "stopIfTrue",
                stop.then_some("1"),
            )));
        }
        Ok(())
    }

    /// The rules that apply to a cell of this sheet (for the Manage Rules
    /// list of the selection).
    pub fn cond_rules_at(&self, cells: &[CellRange]) -> Vec<RuleInfo> {
        self.cond_rules()
            .into_iter()
            .filter(|info| {
                info.ranges
                    .iter()
                    .any(|r| cells.iter().any(|c| c.intersects(r)))
            })
            .collect()
    }
}

/// The start tag of a raw `<cfRule>` with an attribute set (or taken away
/// with `None`).
pub fn set_raw_attribute(raw: &str, name: &str, value: Option<&str>) -> String {
    let Some(end) = raw.find('>') else {
        return raw.to_owned();
    };
    let self_closing = raw[..end].ends_with('/');
    let tag_end = if self_closing { end - 1 } else { end };
    let tag = &raw[..tag_end];
    let key = format!(" {name}=\"");
    let mut out = String::new();
    match tag.find(&key) {
        Some(at) => {
            let value_start = at + key.len();
            let Some(value_len) = tag[value_start..].find('"') else {
                return raw.to_owned();
            };
            out.push_str(&tag[..at]);
            if let Some(value) = value {
                out.push_str(&format!(" {name}=\"{value}\""));
            }
            out.push_str(&tag[value_start + value_len + 1..]);
        }
        None => {
            out.push_str(tag);
            if let Some(value) = value {
                out.push_str(&format!(" {name}=\"{value}\""));
            }
        }
    }
    out.push_str(&raw[tag_end..]);
    out
}

/// What is left of `range` when `cut` is taken out: up to four rectangles.
pub fn subtract(range: CellRange, cut: CellRange) -> Vec<CellRange> {
    if !range.intersects(&cut) {
        return vec![range];
    }
    let mut out = Vec::new();
    let (r, c) = (range, cut);
    if c.first.row > r.first.row {
        out.push(CellRange::new(
            r.first,
            CellRef::new(c.first.row - 1, r.last.col),
        ));
    }
    if c.last.row < r.last.row {
        out.push(CellRange::new(
            CellRef::new(c.last.row + 1, r.first.col),
            r.last,
        ));
    }
    let top = r.first.row.max(c.first.row);
    let bottom = r.last.row.min(c.last.row);
    if c.first.col > r.first.col {
        out.push(CellRange::new(
            CellRef::new(top, r.first.col),
            CellRef::new(bottom, c.first.col - 1),
        ));
    }
    if c.last.col < r.last.col {
        out.push(CellRange::new(
            CellRef::new(top, c.last.col + 1),
            CellRef::new(bottom, r.last.col),
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(text: &str) -> CellRange {
        CellRange::parse(text).unwrap()
    }

    fn rule(kind: Kind) -> Rule {
        Rule::new(kind, Some(Preset::LightRedFill.dxf()))
    }

    #[test]
    fn typed_values_become_formulas_and_back() {
        assert_eq!(operand_formula("10").as_deref(), Some("10"));
        assert_eq!(operand_formula("a\"b").as_deref(), Some("\"a\"\"b\""));
        assert_eq!(operand_formula("=$B$1").as_deref(), Some("$B$1"));
        assert_eq!(operand_formula("  "), None);
        assert_eq!(operand_formula("="), None);
        for text in ["10", "a\"b", "=$B$1", "东京"] {
            let formula = operand_formula(text).unwrap();
            assert_eq!(operand_text(&formula), text);
        }
    }

    #[test]
    fn new_rules_go_on_top_and_the_others_move_down() {
        let mut sheet =
            crate::model::SheetBuilder::new("s", crate::model::SheetKind::Worksheet).finish();
        let mut first = rule(Kind::Blanks(true));
        first.priority = 1;
        sheet.cond_formats.push(CondFormat {
            ranges: vec![range("A1:A5")],
            rules: vec![first],
        });
        sheet
            .add_cond_rule(vec![range("B1:B5")], rule(Kind::Errors(true)))
            .unwrap();
        let list = sheet.cond_rules();
        assert_eq!(list[0].rule.kind, Kind::Errors(true));
        assert_eq!(list[0].rule.priority, 1);
        assert_eq!(list[1].rule.priority, 2);
    }

    #[test]
    fn rules_move_in_priority_and_are_deleted() {
        let mut sheet =
            crate::model::SheetBuilder::new("s", crate::model::SheetKind::Worksheet).finish();
        for kind in [Kind::Blanks(true), Kind::Errors(true), Kind::Blanks(false)] {
            sheet
                .add_cond_rule(vec![range("A1:A5")], rule(kind))
                .unwrap();
        }
        // Newest first: Blanks(false), Errors, Blanks(true).
        let order = |sheet: &Sheet| -> Vec<Kind> {
            sheet
                .cond_rules()
                .into_iter()
                .map(|i| i.rule.kind)
                .collect()
        };
        assert_eq!(
            order(&sheet),
            [Kind::Blanks(false), Kind::Errors(true), Kind::Blanks(true)]
        );
        let middle = sheet.cond_rules()[1].id;
        assert!(sheet.move_cond_rule(middle, true));
        assert_eq!(
            order(&sheet),
            [Kind::Errors(true), Kind::Blanks(false), Kind::Blanks(true)]
        );
        let first = sheet.cond_rules()[0].id;
        assert!(!sheet.move_cond_rule(first, true));
        let last = sheet.cond_rules()[2].id;
        assert!(!sheet.move_cond_rule(last, false));
        sheet.delete_cond_rule(last).unwrap();
        assert_eq!(sheet.cond_rule_count(), 2);
        assert_eq!(
            sheet.delete_cond_rule(RuleId { block: 9, rule: 0 }),
            Err(CondRefusal::Missing)
        );
    }

    #[test]
    fn clearing_the_selection_cuts_ranges() {
        let mut sheet =
            crate::model::SheetBuilder::new("s", crate::model::SheetKind::Worksheet).finish();
        sheet
            .add_cond_rule(vec![range("A1:C3")], rule(Kind::Blanks(true)))
            .unwrap();
        sheet
            .add_cond_rule(vec![range("E1:E2")], rule(Kind::Errors(true)))
            .unwrap();
        assert!(sheet.clear_cond(&[range("B2")]));
        let ranges = &sheet.cond_formats[0].ranges;
        let cells: usize = ranges.iter().map(|r| (r.rows() * r.cols()) as usize).sum();
        assert_eq!(cells, 8, "the middle cell is cut out of A1:C3: {ranges:?}");
        assert!(ranges.iter().all(|r| !r.contains(CellRef::new(1, 1))));
        // Cutting all of a rule's cells deletes it.
        assert!(sheet.clear_cond(&[range("E1:E2")]));
        assert_eq!(sheet.cond_rule_count(), 1);
        assert!(!sheet.clear_cond(&[range("H8")]));
        assert!(sheet.clear_all_cond());
        assert!(!sheet.clear_all_cond());
    }

    #[test]
    fn a_pinned_rule_is_moved_but_not_edited() {
        let mut sheet =
            crate::model::SheetBuilder::new("s", crate::model::SheetKind::Worksheet).finish();
        let mut pinned = rule(Kind::Unsupported("x".into()));
        pinned.raw = Some(Arc::from("<cfRule type=\"x\" priority=\"4\"/>"));
        sheet
            .add_cond_rule(vec![range("A1")], pinned.clone())
            .unwrap();
        let id = sheet.cond_rules()[0].id;
        assert_eq!(
            sheet.replace_cond_rule(id, rule(Kind::Blanks(true))),
            Err(CondRefusal::Pinned)
        );
        sheet.set_cond_stop(id, true).unwrap();
        let raw = sheet.cond_rules()[0].rule.raw.clone().unwrap();
        assert!(raw.contains("stopIfTrue=\"1\""), "{raw}");
        sheet.set_cond_stop(id, false).unwrap();
        let raw = sheet.cond_rules()[0].rule.raw.clone().unwrap();
        assert!(!raw.contains("stopIfTrue"), "{raw}");
    }

    #[test]
    fn a_rule_moved_to_other_cells_leaves_its_block_mates() {
        let mut sheet =
            crate::model::SheetBuilder::new("s", crate::model::SheetKind::Worksheet).finish();
        sheet.cond_formats.push(CondFormat {
            ranges: vec![range("A1:A5")],
            rules: vec![rule(Kind::Blanks(true)), rule(Kind::Errors(true))],
        });
        sheet
            .set_cond_ranges(RuleId { block: 0, rule: 0 }, vec![range("C1:C2")])
            .unwrap();
        assert_eq!(sheet.cond_formats.len(), 2);
        assert_eq!(sheet.cond_formats[0].ranges, [range("A1:A5")]);
        assert_eq!(sheet.cond_formats[1].ranges, [range("C1:C2")]);
        assert_eq!(
            sheet.set_cond_ranges(RuleId { block: 0, rule: 0 }, vec![]),
            Err(CondRefusal::NoRange)
        );
    }

    #[test]
    fn periods_name_their_days() {
        // 2026-12-05 is a Saturday; its serial is 46361.
        let today = crate::format::date_serial(2026, 12, 5, false).unwrap();
        assert_eq!(Period::Today.days(today, false), (today, today));
        assert_eq!(Period::Last7Days.days(today, false), (today - 6.0, today));
        // The week of Sunday 29 November to Saturday 5 December.
        assert_eq!(Period::ThisWeek.days(today, false), (today - 6.0, today));
        assert_eq!(
            Period::NextWeek.days(today, false),
            (today + 1.0, today + 7.0)
        );
        let december = (
            crate::format::date_serial(2026, 12, 1, false).unwrap(),
            crate::format::date_serial(2026, 12, 31, false).unwrap(),
        );
        assert_eq!(Period::ThisMonth.days(today, false), december);
        let january = (
            crate::format::date_serial(2027, 1, 1, false).unwrap(),
            crate::format::date_serial(2027, 1, 31, false).unwrap(),
        );
        assert_eq!(Period::NextMonth.days(today, false), january);
        assert_eq!(
            Period::LastMonth.days(today, false).1,
            crate::format::date_serial(2026, 11, 30, false).unwrap()
        );
        // The 1904 system gives the same weekdays.
        let today = crate::format::date_serial(2026, 12, 5, true).unwrap();
        assert_eq!(Period::ThisWeek.days(today, true), (today - 6.0, today));
    }

    #[test]
    fn icon_sets_get_even_steps_and_their_names() {
        for set in ICON_SETS {
            let Kind::IconSet { steps, .. } = icon_set(set) else {
                panic!("an icon set");
            };
            assert_eq!(steps.len(), usize::from(set.count));
            assert_eq!(IconSet::parse(&set.name()), Some(set), "{}", set.name());
        }
    }
}
