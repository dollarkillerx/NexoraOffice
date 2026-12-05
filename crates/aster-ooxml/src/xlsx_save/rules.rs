//! Writing the rules a sheet keeps: its conditional formats and data
//! validations, from the model, when the person changed them.
//!
//! A sheet whose rules were not changed keeps its bytes. One whose rules
//! were gets every `<conditionalFormatting>` (or its `<dataValidations>`)
//! written again, in place of the old ones; a conditional-format rule the
//! editor does not understand is written exactly as the file had it, with
//! only its priority renumbered. The looks (`dxf`) new rules need go to the
//! end of `<dxfs>` in `styles.xml`, one for each distinct look.

use aster_sheets::cond::{Cfvo, CfvoKind, Compare, CondFormat, Dxf, Kind, Rule, TextTest};
use aster_sheets::cond_edit::set_raw_attribute;
use aster_sheets::style::{Line, LineStyle, Rgba};
use aster_sheets::validation::{Allow, ErrorStyle, ListSource, Validation};
use aster_sheets::{CellRange, CellRef};

use super::{children, escape, split_bom, start_tag, top_level};

/// The worksheet children that come after `<conditionalFormatting>`.
const AFTER_COND: [&str; 22] = [
    "dataValidations",
    "hyperlinks",
    "printOptions",
    "pageMargins",
    "pageSetup",
    "headerFooter",
    "rowBreaks",
    "colBreaks",
    "customProperties",
    "cellWatches",
    "ignoredErrors",
    "smartTags",
    "drawing",
    "legacyDrawing",
    "legacyDrawingHF",
    "drawingHF",
    "picture",
    "oleObjects",
    "controls",
    "webPublishItems",
    "tableParts",
    "extLst",
];

/// The worksheet children that come after `<dataValidations>`.
const AFTER_VALIDATIONS: [&str; 20] = [
    "hyperlinks",
    "printOptions",
    "pageMargins",
    "pageSetup",
    "headerFooter",
    "rowBreaks",
    "colBreaks",
    "customProperties",
    "cellWatches",
    "ignoredErrors",
    "smartTags",
    "drawing",
    "legacyDrawing",
    "legacyDrawingHF",
    "drawingHF",
    "picture",
    "oleObjects",
    "controls",
    "webPublishItems",
    "tableParts",
];

/// The looks added to `styles.xml` by this save: they get the numbers after
/// the ones the file has.
#[derive(Debug, Default)]
pub(super) struct DxfTable {
    existing: usize,
    added: Vec<Dxf>,
}

impl DxfTable {
    pub fn new(existing: usize) -> Self {
        Self {
            existing,
            added: Vec::new(),
        }
    }

    /// The number of a look, added if no look this save added is the same.
    fn id(&mut self, dxf: &Dxf) -> usize {
        let at = self.added.iter().position(|d| d == dxf).unwrap_or_else(|| {
            self.added.push(dxf.clone());
            self.added.len() - 1
        });
        self.existing + at
    }

    pub fn is_empty(&self) -> bool {
        self.added.is_empty()
    }
}

/// How many `<dxf>` the styles part has.
pub(super) fn dxf_count(styles: &[u8]) -> usize {
    let (_, xml) = split_bom(styles);
    let text = String::from_utf8_lossy(xml);
    top_level(xml)
        .into_iter()
        .find(|(name, ..)| name == "dxfs")
        .map_or(0, |(_, start, end)| {
            children(&text[start..end])
                .iter()
                .filter(|(name, _)| name == "dxf")
                .count()
        })
}

fn color(rgba: Rgba) -> String {
    format!("FF{:02X}{:02X}{:02X}", rgba[0], rgba[1], rgba[2])
}

fn line(p: &str, side: &str, line: Option<Line>) -> String {
    let Some(line) = line else {
        return String::new();
    };
    let style = match line.style {
        LineStyle::Hair => "hair",
        LineStyle::Thin => "thin",
        LineStyle::Medium => "medium",
        LineStyle::Thick => "thick",
        LineStyle::Double => "double",
        LineStyle::Dotted => "dotted",
        LineStyle::Dashed => "dashed",
        LineStyle::DashDot => "dashDot",
        LineStyle::DashDotDot => "dashDotDot",
        LineStyle::MediumDashed => "mediumDashed",
        LineStyle::MediumDashDot => "mediumDashDot",
        LineStyle::MediumDashDotDot => "mediumDashDotDot",
        LineStyle::SlantDashDot => "slantDashDot",
    };
    match line.color {
        Some(rgba) => format!(
            "<{p}{side} style=\"{style}\"><{p}color rgb=\"{}\"/></{p}{side}>",
            color(rgba)
        ),
        None => format!("<{p}{side} style=\"{style}\"/>"),
    }
}

/// A `<dxf>` for a look. Its number format is not written: a look the
/// editor makes has none (a file's own keeps its entry).
fn dxf_xml(dxf: &Dxf, p: &str) -> String {
    let mut out = format!("<{p}dxf>");
    let mut font = String::new();
    for (name, value) in [("b", dxf.bold), ("i", dxf.italic), ("strike", dxf.strike)] {
        match value {
            Some(true) => font.push_str(&format!("<{p}{name}/>")),
            Some(false) => font.push_str(&format!("<{p}{name} val=\"0\"/>")),
            None => {}
        }
    }
    match dxf.underline {
        Some(true) => font.push_str(&format!("<{p}u/>")),
        Some(false) => font.push_str(&format!("<{p}u val=\"none\"/>")),
        None => {}
    }
    if let Some(rgba) = dxf.font_color {
        font.push_str(&format!("<{p}color rgb=\"{}\"/>", color(rgba)));
    }
    if !font.is_empty() {
        out.push_str(&format!("<{p}font>{font}</{p}font>"));
    }
    if let Some(rgba) = dxf.fill {
        out.push_str(&format!(
            "<{p}fill><{p}patternFill><{p}bgColor rgb=\"{}\"/></{p}patternFill></{p}fill>",
            color(rgba)
        ));
    }
    if !dxf.borders.is_empty() {
        out.push_str(&format!(
            "<{p}border>{}{}{}{}</{p}border>",
            line(p, "left", dxf.borders.left),
            line(p, "right", dxf.borders.right),
            line(p, "top", dxf.borders.top),
            line(p, "bottom", dxf.borders.bottom),
        ));
    }
    out.push_str(&format!("</{p}dxf>"));
    out
}

/// The styles part with the looks of `table` at the end of `<dxfs>`, in the
/// place the schema gives it when the file has none.
pub(super) fn append_dxfs(styles: &[u8], table: &DxfTable) -> Vec<u8> {
    if table.is_empty() {
        return styles.to_vec();
    }
    let (bom, xml) = split_bom(styles);
    let text = String::from_utf8_lossy(xml).into_owned();
    let top = top_level(xml);
    // The prefix of the part's elements: its root's.
    let root = text
        .match_indices('<')
        .map(|(i, _)| i)
        .find(|i| !text[*i + 1..].starts_with(['?', '!']))
        .unwrap_or(0);
    let (_, root_name) = start_tag(&text[root..]);
    let prefix = root_name
        .rsplit_once(':')
        .map_or(String::new(), |(p, _)| format!("{p}:"));
    let items: String = table.added.iter().map(|d| dxf_xml(d, &prefix)).collect();
    let total = table.existing + table.added.len();
    let found = top.iter().find(|(name, ..)| name == "dxfs");
    let edited = match found {
        Some(&(_, start, end)) => {
            let element = &text[start..end];
            let (tag, name) = start_tag(element);
            let close = format!("</{name}>");
            let counted = super::set_attribute(tag, "count", &total.to_string());
            let new = if tag.ends_with("/>") {
                let open = counted.trim_end_matches("/>");
                format!("{open}>{items}{close}")
            } else {
                let inner = &element[tag.len()..element.rfind("</").unwrap_or(element.len())];
                format!("{counted}{inner}{items}{close}")
            };
            format!("{}{}{}", &text[..start], new, &text[end..])
        }
        None => {
            let at = top
                .iter()
                .find(|(name, ..)| ["tableStyles", "colors", "extLst"].contains(&name.as_str()))
                .map(|(_, start, _)| *start)
                .or_else(|| text.rfind("</"))
                .unwrap_or(text.len());
            let element = format!("<{prefix}dxfs count=\"{total}\">{items}</{prefix}dxfs>");
            format!("{}{}{}", &text[..at], element, &text[at..])
        }
    };
    [bom, edited.as_bytes()].concat()
}

fn sqref(ranges: &[CellRange]) -> String {
    ranges
        .iter()
        .map(|range| {
            if range.first == range.last {
                range.first.to_string()
            } else {
                format!("{}:{}", range.first, range.last)
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn cfvo(p: &str, value: &Cfvo) -> String {
    let kind = match value.kind {
        CfvoKind::Num => "num",
        CfvoKind::Percent => "percent",
        CfvoKind::Percentile => "percentile",
        CfvoKind::Min => "min",
        CfvoKind::Max => "max",
        CfvoKind::Formula => "formula",
    };
    let mut out = format!("<{p}cfvo type=\"{kind}\"");
    if !matches!(value.kind, CfvoKind::Min | CfvoKind::Max) {
        out.push_str(&format!(" val=\"{}\"", escape(&value.value)));
    }
    if !value.gte {
        out.push_str(" gte=\"0\"");
    }
    out.push_str("/>");
    out
}

/// A quoted text for a formula.
fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "\"\""))
}

/// The formula Excel writes with a time period rule, over the first cell.
fn period_formula(period: aster_sheets::cond::Period, cell: &str) -> String {
    use aster_sheets::cond::Period::*;
    let floor = format!("FLOOR({cell},1)");
    let month = |shift: &str| {
        format!(
            "AND(MONTH({cell})=MONTH(EDATE(TODAY(),{shift})),YEAR({cell})=YEAR(EDATE(TODAY(),{shift})))"
        )
    };
    match period {
        Today => format!("{floor}=TODAY()"),
        Yesterday => format!("{floor}=TODAY()-1"),
        Tomorrow => format!("{floor}=TODAY()+1"),
        Last7Days => format!("AND(TODAY()-{floor}<=6,{floor}<=TODAY())"),
        ThisMonth => format!("AND(MONTH({cell})=MONTH(TODAY()),YEAR({cell})=YEAR(TODAY()))"),
        LastMonth => month("0-1"),
        NextMonth => month("0+1"),
        ThisWeek => format!(
            "AND(TODAY()-ROUNDDOWN({cell},0)<=WEEKDAY(TODAY())-1,ROUNDDOWN({cell},0)-TODAY()<=7-WEEKDAY(TODAY()))"
        ),
        LastWeek => format!(
            "AND(TODAY()-ROUNDDOWN({cell},0)>=(WEEKDAY(TODAY())),TODAY()-ROUNDDOWN({cell},0)<(WEEKDAY(TODAY())+7))"
        ),
        NextWeek => format!(
            "AND(ROUNDDOWN({cell},0)-TODAY()>(7-WEEKDAY(TODAY())),ROUNDDOWN({cell},0)-TODAY()<(15-WEEKDAY(TODAY())))"
        ),
    }
}

/// One `<cfRule>` for a rule of the model.
fn rule_xml(rule: &Rule, anchor: CellRef, p: &str, dxfs: &mut DxfTable) -> Option<String> {
    let priority = rule.priority.max(1);
    if let Some(raw) = &rule.raw {
        return Some(set_raw_attribute(
            raw,
            "priority",
            Some(&priority.to_string()),
        ));
    }
    let cell = anchor.to_string();
    let mut attributes = String::new();
    let mut inner = String::new();
    let formula = |text: &str| format!("<{p}formula>{}</{p}formula>", escape(text));
    let type_name = match &rule.kind {
        Kind::CellIs { op, first, second } => {
            let operator = match op {
                Compare::Less => "lessThan",
                Compare::LessEqual => "lessThanOrEqual",
                Compare::Equal => "equal",
                Compare::NotEqual => "notEqual",
                Compare::GreaterEqual => "greaterThanOrEqual",
                Compare::Greater => "greaterThan",
                Compare::Between => "between",
                Compare::NotBetween => "notBetween",
            };
            attributes.push_str(&format!(" operator=\"{operator}\""));
            inner.push_str(&formula(first));
            if let Some(second) = second {
                inner.push_str(&formula(second));
            }
            "cellIs"
        }
        Kind::Expression(text) => {
            inner.push_str(&formula(text));
            "expression"
        }
        Kind::Text { test, text } => {
            let (name, operator, body) = match test {
                TextTest::Contains => (
                    "containsText",
                    "containsText",
                    format!("NOT(ISERROR(SEARCH({},{cell})))", quoted(text)),
                ),
                TextTest::NotContains => (
                    "notContainsText",
                    "notContains",
                    format!("ISERROR(SEARCH({},{cell}))", quoted(text)),
                ),
                TextTest::Begins => (
                    "beginsWith",
                    "beginsWith",
                    format!("LEFT({cell},LEN({0}))={0}", quoted(text)),
                ),
                TextTest::Ends => (
                    "endsWith",
                    "endsWith",
                    format!("RIGHT({cell},LEN({0}))={0}", quoted(text)),
                ),
            };
            attributes.push_str(&format!(
                " operator=\"{operator}\" text=\"{}\"",
                escape(text)
            ));
            inner.push_str(&formula(&body));
            name
        }
        Kind::Blanks(true) => {
            inner.push_str(&formula(&format!("LEN(TRIM({cell}))=0")));
            "containsBlanks"
        }
        Kind::Blanks(false) => {
            inner.push_str(&formula(&format!("LEN(TRIM({cell}))>0")));
            "notContainsBlanks"
        }
        Kind::Errors(true) => {
            inner.push_str(&formula(&format!("ISERROR({cell})")));
            "containsErrors"
        }
        Kind::Errors(false) => {
            inner.push_str(&formula(&format!("NOT(ISERROR({cell}))")));
            "notContainsErrors"
        }
        Kind::Duplicates { unique: false } => "duplicateValues",
        Kind::Duplicates { unique: true } => "uniqueValues",
        Kind::Top {
            rank,
            percent,
            bottom,
        } => {
            if *percent {
                attributes.push_str(" percent=\"1\"");
            }
            if *bottom {
                attributes.push_str(" bottom=\"1\"");
            }
            attributes.push_str(&format!(" rank=\"{rank}\""));
            "top10"
        }
        Kind::Average {
            above,
            equal,
            std_dev,
        } => {
            if !above {
                attributes.push_str(" aboveAverage=\"0\"");
            }
            if *equal {
                attributes.push_str(" equalAverage=\"1\"");
            }
            if *std_dev > 0 {
                attributes.push_str(&format!(" stdDev=\"{std_dev}\""));
            }
            "aboveAverage"
        }
        Kind::TimePeriod(period) => {
            attributes.push_str(&format!(" timePeriod=\"{}\"", period.name()));
            inner.push_str(&formula(&period_formula(*period, &cell)));
            "timePeriod"
        }
        Kind::ColorScale(stops) => {
            let values: String = stops.iter().map(|(v, _)| cfvo(p, v)).collect();
            let colors: String = stops
                .iter()
                .map(|(_, c)| format!("<{p}color rgb=\"{}\"/>", color(*c)))
                .collect();
            inner.push_str(&format!("<{p}colorScale>{values}{colors}</{p}colorScale>"));
            "colorScale"
        }
        Kind::DataBar {
            min,
            max,
            color: shade,
            min_length,
            max_length,
            show_value,
        } => {
            let mut bar = String::new();
            if *min_length != 10 {
                bar.push_str(&format!(" minLength=\"{min_length}\""));
            }
            if *max_length != 90 {
                bar.push_str(&format!(" maxLength=\"{max_length}\""));
            }
            if !show_value {
                bar.push_str(" showValue=\"0\"");
            }
            inner.push_str(&format!(
                "<{p}dataBar{bar}>{}{}<{p}color rgb=\"{}\"/></{p}dataBar>",
                cfvo(p, min),
                cfvo(p, max),
                color(*shade)
            ));
            "dataBar"
        }
        Kind::IconSet {
            set,
            steps,
            reverse,
            show_value,
        } => {
            let mut head = format!(" iconSet=\"{}\"", set.name());
            if !show_value {
                head.push_str(" showValue=\"0\"");
            }
            if *reverse {
                head.push_str(" reverse=\"1\"");
            }
            let values: String = steps.iter().map(|v| cfvo(p, v)).collect();
            inner.push_str(&format!("<{p}iconSet{head}>{values}</{p}iconSet>"));
            "iconSet"
        }
        Kind::Unsupported(_) => return None,
    };
    let mut head = format!("<{p}cfRule type=\"{type_name}\"");
    if let Some(dxf) = &rule.dxf {
        let id = rule.dxf_id.map_or_else(|| dxfs.id(dxf), |id| id as usize);
        head.push_str(&format!(" dxfId=\"{id}\""));
    }
    head.push_str(&format!(" priority=\"{priority}\""));
    if rule.stop_if_true {
        head.push_str(" stopIfTrue=\"1\"");
    }
    head.push_str(&attributes);
    Some(if inner.is_empty() {
        format!("{head}/>")
    } else {
        format!("{head}>{inner}</{p}cfRule>")
    })
}

/// The prefix of a worksheet's elements: its `<sheetData>`'s.
fn prefix_of(text: &str, top: &[(String, usize, usize)]) -> String {
    top.iter()
        .find(|(name, ..)| name == "sheetData")
        .map(|(_, start, _)| {
            let (_, name) = start_tag(&text[*start..]);
            name.rsplit_once(':')
                .map_or(String::new(), |(p, _)| format!("{p}:"))
        })
        .unwrap_or_default()
}

/// The worksheet with every `<conditionalFormatting>` taken away and the
/// model's written at the first one's place (or where the schema has them).
pub(super) fn conditional_xml(
    bytes: &[u8],
    formats: &[CondFormat],
    dxfs: &mut DxfTable,
) -> Vec<u8> {
    let (bom, xml) = split_bom(bytes);
    let text = String::from_utf8_lossy(xml).into_owned();
    let top = top_level(xml);
    let p = prefix_of(&text, &top);
    let mut new = String::new();
    for format in formats {
        let anchor = format.anchor();
        let rules: String = format
            .rules
            .iter()
            .filter_map(|rule| rule_xml(rule, anchor, &p, dxfs))
            .collect();
        if rules.is_empty() || format.ranges.is_empty() {
            continue;
        }
        new.push_str(&format!(
            "<{p}conditionalFormatting sqref=\"{}\">{rules}</{p}conditionalFormatting>",
            sqref(&format.ranges)
        ));
    }
    replace_elements(bom, &text, &top, "conditionalFormatting", &AFTER_COND, &new)
}

/// `new` in place of the elements called `name` of the worksheet.
fn replace_elements(
    bom: &[u8],
    text: &str,
    top: &[(String, usize, usize)],
    name: &str,
    after: &[&str],
    new: &str,
) -> Vec<u8> {
    let old: Vec<(usize, usize)> = top
        .iter()
        .filter(|(n, ..)| n == name)
        .map(|(_, start, end)| (*start, *end))
        .collect();
    let at = old.first().map(|(start, _)| *start).unwrap_or_else(|| {
        top.iter()
            .find(|(n, ..)| after.contains(&n.as_str()))
            .map(|(_, start, _)| *start)
            .unwrap_or_else(|| text.rfind("</").unwrap_or(text.len()))
    });
    let mut out = String::with_capacity(text.len() + new.len());
    let mut last = 0usize;
    let mut placed = false;
    for (start, end) in old {
        if !placed && at <= start {
            out.push_str(&text[last..at]);
            out.push_str(new);
            last = at;
            placed = true;
        }
        out.push_str(&text[last..start]);
        last = end;
    }
    if !placed {
        out.push_str(&text[last..at]);
        out.push_str(new);
        last = at;
    }
    out.push_str(&text[last..]);
    [bom, out.as_bytes()].concat()
}

/// The longest title and message Excel takes.
const TITLE_MAX: usize = 32;
const MESSAGE_MAX: usize = 255;

fn clipped(text: &str, most: usize) -> String {
    text.chars().take(most).collect()
}

fn attribute_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        // Line breaks and tabs in an attribute must be written as numbers,
        // or they read back as spaces.
        .replace('\r', "&#13;")
        .replace('\n', "&#10;")
        .replace('\t', "&#9;")
}

/// The `<dataValidations>` element for rules; empty for none.
pub(super) fn validations_element(rules: &[Validation], p: &str) -> String {
    if rules.is_empty() {
        return String::new();
    }
    let mut items = String::new();
    for rule in rules {
        let mut attributes = String::new();
        if rule.allow != Allow::Any {
            attributes.push_str(&format!(" type=\"{}\"", rule.allow.name()));
        }
        match rule.style {
            ErrorStyle::Stop => {}
            ErrorStyle::Warning => attributes.push_str(" errorStyle=\"warning\""),
            ErrorStyle::Information => attributes.push_str(" errorStyle=\"information\""),
        }
        if rule.allow.compares() && rule.operator != aster_sheets::validation::Operator::Between {
            attributes.push_str(&format!(" operator=\"{}\"", rule.operator.name()));
        }
        if rule.allow_blank {
            attributes.push_str(" allowBlank=\"1\"");
        }
        if rule.allow == Allow::List && !rule.show_arrow {
            attributes.push_str(" showDropDown=\"1\"");
        }
        if rule.show_input {
            attributes.push_str(" showInputMessage=\"1\"");
        }
        if rule.show_error {
            attributes.push_str(" showErrorMessage=\"1\"");
        }
        for (name, value, most) in [
            ("errorTitle", &rule.error_title, TITLE_MAX),
            ("error", &rule.error, MESSAGE_MAX),
            ("promptTitle", &rule.input_title, TITLE_MAX),
            ("prompt", &rule.input, MESSAGE_MAX),
        ] {
            if !value.is_empty() {
                attributes.push_str(&format!(
                    " {name}=\"{}\"",
                    attribute_text(&clipped(value, most))
                ));
            }
        }
        let first = match rule.allow {
            Allow::Any => None,
            Allow::List => Some(match &rule.source {
                ListSource::Items(list) => {
                    format!("\"{}\"", list.join(",").replace('"', "\"\""))
                }
                ListSource::Formula(formula) => formula.clone(),
            }),
            _ => Some(rule.first.clone()),
        };
        let mut formulas = String::new();
        if let Some(first) = first {
            formulas.push_str(&format!(
                "<{p}formula1>{}</{p}formula1>",
                attribute_text(&first).replace("&quot;", "\"")
            ));
        }
        if rule.allow.compares() && rule.operator.two() {
            formulas.push_str(&format!(
                "<{p}formula2>{}</{p}formula2>",
                attribute_text(&rule.second).replace("&quot;", "\"")
            ));
        }
        items.push_str(&format!(
            "<{p}dataValidation{attributes} sqref=\"{}\">{formulas}</{p}dataValidation>",
            sqref(&rule.ranges),
        ));
    }
    format!(
        "<{p}dataValidations count=\"{}\">{items}</{p}dataValidations>",
        rules.len()
    )
}

/// The worksheet with its `<dataValidations>` written again from the
/// model's rules, or taken away when there are none.
pub(super) fn validations_replace_xml(bytes: &[u8], rules: &[Validation]) -> Vec<u8> {
    let (bom, xml) = split_bom(bytes);
    let text = String::from_utf8_lossy(xml).into_owned();
    let top = top_level(xml);
    let p = prefix_of(&text, &top);
    let new = validations_element(rules, &p);
    replace_elements(
        bom,
        &text,
        &top,
        "dataValidations",
        &AFTER_VALIDATIONS,
        &new,
    )
}
