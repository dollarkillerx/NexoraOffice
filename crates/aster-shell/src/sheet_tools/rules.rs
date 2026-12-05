//! `conditional_format`: add rules that colour cells by their values, or
//! take them away.

use aster_sheets::Change;
use aster_sheets::cond::{Cfvo, CfvoKind, Compare, Dxf, IconSet, Kind, Period, TextTest};
use aster_sheets::cond_edit::{self, CondRefusal, Preset, operand_formula};
use serde_json::{Map, Value, json};

use super::args;
use super::scene;
use crate::office::{ManageOp, SheetTab};

const KINDS: &[&str] = &[
    "compare",
    "text",
    "dates",
    "duplicates",
    "rank",
    "average",
    "data_bar",
    "color_scale",
    "icon_set",
    "formula",
];

const LOOKS: &[&str] = &[
    "red_fill_dark_red_text",
    "yellow_fill_dark_yellow_text",
    "green_fill_dark_green_text",
    "light_red_fill",
    "red_text",
    "red_border",
];

pub(super) fn run(tab: &mut SheetTab, a: &Value) -> Result<(String, Vec<Change>), String> {
    let op = args::word(a, "op", &["add", "delete"])?
        .ok_or("`op` is needed: add or delete")?
        .to_ascii_lowercase();
    let sheet = super::sheet_index(tab, a)?;
    let scene = scene::begin(tab, sheet)?;
    let mut extra = Map::new();
    if op == "add" {
        let target = args::target(a, "range")?;
        let range = scene::cells_only(target, "`range`")?;
        let (kind, dxf) = rule(a)?;
        scene::aim(tab, sheet, range);
        tab.add_cond_rule(kind, dxf).map_err(refusal)?;
        extra.insert("range".into(), json!(range.to_string()));
    } else {
        delete(tab, sheet, a, &mut extra)?;
    }
    scene::finish(tab, scene, extra)
}

fn refusal(r: CondRefusal) -> String {
    match r {
        CondRefusal::TooMany => "the sheet holds as many rules as it may".to_owned(),
        CondRefusal::Missing => "no such rule: read the sheet again".to_owned(),
        CondRefusal::Pinned => {
            "the rule has the file's own text and is not changed here".to_owned()
        }
        CondRefusal::NoRange => "there are no cells to put the rule on".to_owned(),
    }
}

fn delete(
    tab: &mut SheetTab,
    sheet: usize,
    a: &Value,
    extra: &mut Map<String, Value>,
) -> Result<(), String> {
    if args::flag(a, "all")? == Some(true) {
        tab.clear_cond_rules(true);
        return Ok(());
    }
    if let Some(list) = a["indexes"].as_array().filter(|l| !l.is_empty()) {
        let rules = tab.cond_rule_list(true);
        let mut ids = Vec::new();
        for n in list {
            let n = n
                .as_u64()
                .filter(|n| (1..=rules.len() as u64).contains(n))
                .ok_or_else(|| format!("rule numbers run from 1 to {}", rules.len()))?;
            ids.push(rules[n as usize - 1].id);
        }
        ids.sort_unstable();
        ids.dedup();
        let depth = tab.history.depth();
        // From the last block and rule, so that the places of the others
        // stay true.
        for id in ids.into_iter().rev() {
            tab.manage_cond_rule(ManageOp::Delete(id))
                .map_err(refusal)?;
        }
        tab.join_steps(depth);
        return Ok(());
    }
    if let Some(range) = args::optional_target(a, "range")? {
        let range = scene::cells_only(range, "`range`")?;
        scene::aim(tab, sheet, range);
        tab.clear_cond_rules(false);
        extra.insert("range".into(), json!(range.to_string()));
        return Ok(());
    }
    Err("delete needs `indexes`, `all` or a `range`".to_owned())
}

/// A rule is written with values; one that names a formula is checked like
/// a cell's own formula.
fn operand(text: &str, name: &str) -> Result<String, String> {
    let formula = operand_formula(text).ok_or_else(|| format!("`{name}` is needed"))?;
    if text.trim().starts_with('=')
        && let Some(why) = super::reaches_outside(&formula)
    {
        return Err(format!(
            "`{name}` could reach outside the workbook ({why}); only the user enters formulas like that"
        ));
    }
    Ok(formula)
}

fn value_arg(a: &Value, name: &str) -> Option<String> {
    match &a[name] {
        Value::String(s) if !s.trim().is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn cfvo(kind: CfvoKind, value: &str) -> Cfvo {
    Cfvo {
        kind,
        value: value.to_owned(),
        gte: true,
    }
}

fn period(word: &str) -> Option<Period> {
    Some(match word {
        "yesterday" => Period::Yesterday,
        "today" => Period::Today,
        "tomorrow" => Period::Tomorrow,
        "last_7_days" => Period::Last7Days,
        "last_week" => Period::LastWeek,
        "this_week" => Period::ThisWeek,
        "next_week" => Period::NextWeek,
        "last_month" => Period::LastMonth,
        "this_month" => Period::ThisMonth,
        "next_month" => Period::NextMonth,
        _ => return None,
    })
}

fn look(a: &Value) -> Result<Dxf, String> {
    let fill = args::text(a, "fill");
    let font = args::text(a, "font_color");
    let bold = args::flag(a, "bold")?;
    let italic = args::flag(a, "italic")?;
    if fill.is_some() || font.is_some() || bold.is_some() || italic.is_some() {
        return Ok(Dxf {
            fill: fill.map(|c| args::solid(c, "fill")).transpose()?,
            font_color: font.map(|c| args::solid(c, "font_color")).transpose()?,
            bold,
            italic,
            ..Dxf::default()
        });
    }
    let word = args::word(a, "look", LOOKS)?.unwrap_or(LOOKS[0]);
    let at = LOOKS
        .iter()
        .position(|l| l.eq_ignore_ascii_case(word))
        .unwrap_or(0);
    Ok(Preset::ALL[at].dxf())
}

fn rule(a: &Value) -> Result<(Kind, Option<Dxf>), String> {
    let kind = args::word(a, "kind", KINDS)?
        .ok_or_else(|| format!("`kind` is needed: one of {}", KINDS.join(", ")))?
        .to_ascii_lowercase();
    let dxf = || look(a).map(Some);
    Ok(match kind.as_str() {
        "compare" => {
            let test = args::word(
                a,
                "test",
                &[
                    "greater",
                    "greater_equal",
                    "less",
                    "less_equal",
                    "equal",
                    "not_equal",
                    "between",
                    "not_between",
                ],
            )?
            .ok_or("`test` is needed for compare")?;
            let op = match test.to_ascii_lowercase().as_str() {
                "greater" => Compare::Greater,
                "greater_equal" => Compare::GreaterEqual,
                "less" => Compare::Less,
                "less_equal" => Compare::LessEqual,
                "equal" => Compare::Equal,
                "not_equal" => Compare::NotEqual,
                "between" => Compare::Between,
                _ => Compare::NotBetween,
            };
            let first = operand(&value_arg(a, "value").ok_or("`value` is needed")?, "value")?;
            let second = if matches!(op, Compare::Between | Compare::NotBetween) {
                let v = value_arg(a, "value2").ok_or("`value2` is needed for between")?;
                Some(operand(&v, "value2")?.into())
            } else {
                None
            };
            (
                Kind::CellIs {
                    op,
                    first: first.into(),
                    second,
                },
                dxf()?,
            )
        }
        "text" => {
            let test = match args::word(
                a,
                "test",
                &["contains", "not_contains", "begins_with", "ends_with"],
            )?
            .unwrap_or("contains")
            .to_ascii_lowercase()
            .as_str()
            {
                "not_contains" => TextTest::NotContains,
                "begins_with" => TextTest::Begins,
                "ends_with" => TextTest::Ends,
                _ => TextTest::Contains,
            };
            let text = args::text(a, "value").ok_or("`value` is needed: the text to find")?;
            (
                Kind::Text {
                    test,
                    text: text.into(),
                },
                dxf()?,
            )
        }
        "dates" => {
            let word = args::word(
                a,
                "period",
                &[
                    "yesterday",
                    "today",
                    "tomorrow",
                    "last_7_days",
                    "last_week",
                    "this_week",
                    "next_week",
                    "last_month",
                    "this_month",
                    "next_month",
                ],
            )?
            .ok_or("`period` is needed for dates")?;
            let period = period(&word.to_ascii_lowercase()).ok_or("unknown `period`")?;
            (Kind::TimePeriod(period), dxf()?)
        }
        "duplicates" => (
            Kind::Duplicates {
                unique: args::flag(a, "unique")?.unwrap_or(false),
            },
            dxf()?,
        ),
        "rank" => {
            let rank = args::integer(a, "rank", 1, 1000)?.unwrap_or(10) as u32;
            let percent = args::flag(a, "percent")?.unwrap_or(false);
            if percent && rank > 100 {
                return Err("`rank` is at most 100 with `percent`".to_owned());
            }
            (
                Kind::Top {
                    rank,
                    percent,
                    bottom: args::flag(a, "bottom")?.unwrap_or(false),
                },
                dxf()?,
            )
        }
        "average" => (
            Kind::Average {
                above: args::flag(a, "above")?.unwrap_or(true),
                equal: false,
                std_dev: 0,
            },
            dxf()?,
        ),
        "data_bar" => {
            let color = match args::text(a, "color") {
                Some(c) => args::solid(c, "color")?,
                None => cond_edit::rgb(cond_edit::BAR_COLORS[0]),
            };
            (cond_edit::data_bar(color), None)
        }
        "color_scale" => {
            let colors = a["colors"]
                .as_array()
                .filter(|c| (2..=3).contains(&c.len()))
                .ok_or("`colors` is needed: 2 or 3 colours, lowest value first")?;
            let mut stops = Vec::new();
            let last = colors.len() - 1;
            for (i, c) in colors.iter().enumerate() {
                let c = args::solid(c.as_str().ok_or("`colors` must be texts")?, "colors")?;
                let at = if i == 0 {
                    cfvo(CfvoKind::Min, "")
                } else if i == last {
                    cfvo(CfvoKind::Max, "")
                } else {
                    cfvo(CfvoKind::Percentile, "50")
                };
                stops.push((at, c));
            }
            (Kind::ColorScale(stops), None)
        }
        "icon_set" => {
            let name = args::text(a, "icons").ok_or("`icons` is needed, like 3Arrows")?;
            let set = IconSet::parse(name).ok_or_else(|| format!("unknown `icons` {name:?}"))?;
            (cond_edit::icon_set(set), None)
        }
        _ => {
            let formula = args::text(a, "formula").ok_or("`formula` is needed, like =A2>100")?;
            if !formula.starts_with('=') {
                return Err("`formula` is written with its =, like =A2>100".to_owned());
            }
            let formula = operand(formula, "formula")?;
            (Kind::Expression(formula.into()), dxf()?)
        }
    })
}
