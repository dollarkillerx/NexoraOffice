//! What the Markdown tools of the MCP endpoint do to a text: reading it in
//! lines, searching it, and planning a change as edits. The names,
//! arguments, limits and answers follow the desktop application's tools
//! (`read_document` and the rest); lines are split by `\n` only.
//!
//! Nothing here touches a room: a planned change is handed to the room as a
//! [`Planner`], which runs on the text as it is at that moment.

use std::ops::Range;
use std::sync::atomic::AtomicBool;

use aster_markdown::search::{Finder, Query};
use aster_markdown::structure;
use serde_json::{Value, json};

use super::MAX_EDITS;
use crate::protocol::TextEdit;
use crate::room::Plan;

/// How many lines `read_document` gives when not told.
const DEFAULT_LINES: usize = 400;
/// The most lines one `read_document` call gives.
const MAX_LINES: usize = 2_000;
/// The most lines `search_document` lists.
const MAX_FOUND_LINES: usize = 200;
/// A found line longer than this is shortened.
const FOUND_LINE_CHARS: usize = 300;

fn string<'a>(args: &'a Value, name: &str) -> Result<&'a str, String> {
    args[name]
        .as_str()
        .ok_or_else(|| format!("`{name}` is needed and must be a string"))
}

fn number(args: &Value, name: &str) -> Result<Option<usize>, String> {
    match &args[name] {
        Value::Null => Ok(None),
        value => value
            .as_u64()
            .map(|n| Some(n as usize))
            .ok_or_else(|| format!("`{name}` must be a whole number")),
    }
}

fn flag(args: &Value, name: &str) -> Result<Option<bool>, String> {
    match &args[name] {
        Value::Null => Ok(None),
        value => value
            .as_bool()
            .map(Some)
            .ok_or_else(|| format!("`{name}` must be true or false")),
    }
}

/// Where each line starts, as byte offsets. A final line break starts an
/// empty last line, as an editor shows it.
fn line_starts(text: &str) -> Vec<usize> {
    std::iter::once(0)
        .chain(text.match_indices('\n').map(|(at, _)| at + 1))
        .collect()
}

/// The text of line `line` (0-based), without its line break.
fn line_text<'a>(text: &'a str, starts: &[usize], line: usize) -> &'a str {
    let end = starts.get(line + 1).map_or(text.len(), |next| next - 1);
    &text[starts[line]..end]
}

/// The 0-based line a byte offset is on.
fn line_of(starts: &[usize], offset: usize) -> usize {
    starts.partition_point(|start| *start <= offset) - 1
}

pub fn read(text: &str, args: &Value) -> Result<String, String> {
    let starts = line_starts(text);
    let total = starts.len();
    let first = number(args, "start_line")?
        .unwrap_or(1)
        .clamp(1, total.max(1));
    let count = number(args, "max_lines")?
        .unwrap_or(DEFAULT_LINES)
        .clamp(1, MAX_LINES);
    let last = (first + count - 1).min(total);
    let mut out = format!("[lines {first}-{last} of {total}]\n");
    for line in first..=last {
        out.push_str(&format!("{line}: {}\n", line_text(text, &starts, line - 1)));
    }
    if last < total {
        out.push_str(&format!(
            "[{} more lines; read on with start_line {}]\n",
            total - last,
            last + 1
        ));
    }
    Ok(out)
}

pub fn outline(text: &str) -> String {
    let headings: Vec<Value> = structure::headings(text)
        .into_iter()
        .map(|h| json!({ "level": h.level, "text": h.text, "line": h.line }))
        .collect();
    json!({ "headings": headings }).to_string()
}

fn finder(args: &Value, pattern: &str, case_default: bool) -> Result<Finder, String> {
    let query = Query {
        pattern: pattern.to_owned(),
        case_sensitive: flag(args, "case_sensitive")?.unwrap_or(case_default),
        whole_word: false,
        regex: flag(args, "regex")?.unwrap_or(false),
    };
    Finder::new(&query)
        .map_err(|error| format!("the regular expression does not compile: {error}"))?
        .ok_or_else(|| "nothing to look for".to_owned())
}

pub fn search(text: &str, args: &Value) -> Result<String, String> {
    let finder = finder(args, string(args, "query")?, false)?;
    let found = finder
        .find_all(text, &AtomicBool::new(false), |_| {})
        .unwrap_or_default();
    let starts = line_starts(text);
    let mut lines: Vec<usize> = found
        .matches
        .iter()
        .map(|m| line_of(&starts, m.start))
        .collect();
    lines.dedup();
    let mut out = format!(
        "[{} matches on {} lines]\n",
        found.matches.len(),
        lines.len()
    );
    for line in lines.iter().take(MAX_FOUND_LINES) {
        let shown: String = line_text(text, &starts, *line)
            .chars()
            .take(FOUND_LINE_CHARS)
            .collect();
        out.push_str(&format!("{}: {shown}\n", line + 1));
    }
    if lines.len() > MAX_FOUND_LINES {
        out.push_str(&format!(
            "[{} more lines not listed]\n",
            lines.len() - MAX_FOUND_LINES
        ));
    }
    Ok(out)
}

/// Text from a tool as a document holds it: line ends are `\n`, and a NUL
/// is refused.
fn clean(text: &str) -> Result<String, String> {
    if text.contains('\0') {
        return Err("the text holds a NUL character".to_owned());
    }
    Ok(text.replace("\r\n", "\n").replace('\r', "\n"))
}

/// The edits that turn `text` into what it becomes when each byte range of
/// `changes` (in order, not overlapping) is replaced. Only what differs is
/// in them: what a replacement shares with the start and end of what it
/// replaces stays out, a replacement that changes nothing is dropped, and
/// edits that touch become one. Positions are UTF-16 units, found in one
/// pass over the text. More edits than a change may hold become one edit
/// from the first difference to the last.
pub fn edits_for(text: &str, changes: Vec<(Range<usize>, String)>) -> Vec<TextEdit> {
    // (byte range, replacement) with the shared start and end taken off.
    let mut trimmed: Vec<(Range<usize>, &str)> = Vec::new();
    for (range, with) in &changes {
        let old = &text[range.clone()];
        let mut start = 0;
        for (a, b) in old.chars().zip(with.chars()) {
            if a != b {
                break;
            }
            start += a.len_utf8();
        }
        let (old, with_rest) = (&old[start..], &with[start..]);
        let mut end = 0;
        for (a, b) in old.chars().rev().zip(with_rest.chars().rev()) {
            if a != b {
                break;
            }
            end += a.len_utf8();
        }
        let from = range.start + start;
        let to = range.end - end;
        let put = &with_rest[..with_rest.len() - end];
        if from == to && put.is_empty() {
            continue;
        }
        trimmed.push((from..to, put));
    }
    if trimmed.len() > MAX_EDITS {
        let first = trimmed[0].0.start;
        let last = trimmed[trimmed.len() - 1].0.end;
        let mut put = String::new();
        let mut at = first;
        for (range, with) in &trimmed {
            put.push_str(&text[at..range.start]);
            put.push_str(with);
            at = range.end;
        }
        return edits_for(text, vec![(first..last, put)]);
    }
    // Byte offsets to UTF-16 units in one walk, merging edits that touch.
    let mut edits: Vec<TextEdit> = Vec::new();
    let mut bytes = 0;
    let mut units = 0u64;
    let mut at_end_of_last: Option<usize> = None;
    for (range, with) in trimmed {
        units += crate::text::utf16_len(&text[bytes..range.start]) as u64;
        let del = crate::text::utf16_len(&text[range.start..range.end]) as u64;
        bytes = range.end;
        match edits.last_mut() {
            Some(last) if at_end_of_last == Some(range.start) => {
                last.del += del;
                last.ins.push_str(with);
            }
            _ => edits.push(TextEdit {
                at: units,
                del,
                ins: with.to_owned(),
            }),
        }
        at_end_of_last = Some(range.end);
        units += del;
    }
    edits
}

/// The change `insert_text` makes.
pub fn plan_insert(args: &Value) -> Result<impl Fn(&str) -> Result<Plan, String> + use<>, String> {
    let put = clean(string(args, "text")?)?;
    let position = string(args, "position")?.to_owned();
    let line = number(args, "line")?;
    if !matches!(position.as_str(), "start" | "end" | "line") {
        return Err("position is \"start\", \"end\" or \"line\"".to_owned());
    }
    if position == "line" && line.is_none() {
        return Err("position \"line\" needs `line`".to_owned());
    }
    Ok(move |text: &str| {
        let starts = line_starts(text);
        let total = starts.len();
        let (at, shown) = match position.as_str() {
            "start" => (0, 1),
            "end" => (text.len(), total),
            _ => {
                let line = line.unwrap_or(0);
                if line == 0 || line > total + 1 {
                    return Err(format!(
                        "line {line} is outside the document (1 to {total})"
                    ));
                }
                if line > total {
                    (text.len(), total)
                } else {
                    (starts[line - 1], line)
                }
            }
        };
        Ok(Plan {
            edits: edits_for(text, vec![(at..at, put.clone())]),
            said: json!({
                "ok": true,
                "did": "inserted",
                "line": shown,
                "chars": put.chars().count(),
            })
            .to_string(),
        })
    })
}

/// The change `replace_lines` makes. Empty text deletes the lines with one
/// of their line breaks, so that no empty line is left in their place.
pub fn plan_replace_lines(
    args: &Value,
) -> Result<impl Fn(&str) -> Result<Plan, String> + use<>, String> {
    let (Some(first), Some(last)) = (number(args, "start_line")?, number(args, "end_line")?) else {
        return Err("start_line and end_line are needed".to_owned());
    };
    let put = clean(string(args, "text")?)?;
    Ok(move |text: &str| {
        let starts = line_starts(text);
        let total = starts.len();
        if first == 0 || last < first || last > total {
            return Err(format!(
                "lines {first} to {last} are not in the document (1 to {total})"
            ));
        }
        let start = starts[first - 1];
        let end = starts.get(last).map_or(text.len(), |next| next - 1);
        let range = if !put.is_empty() {
            start..end
        } else if last < total {
            start..starts[last]
        } else if first > 1 {
            start - 1..end
        } else {
            start..end
        };
        Ok(Plan {
            edits: edits_for(text, vec![(range, put.clone())]),
            said: json!({
                "ok": true,
                "did": if put.is_empty() { "deleted the lines" } else { "replaced the lines" },
                "line": first,
                "chars": put.chars().count(),
            })
            .to_string(),
        })
    })
}

/// The change `find_and_replace` makes: one match must exist unless `all`
/// is true.
pub fn plan_find_and_replace(
    args: &Value,
) -> Result<impl Fn(&str) -> Result<Plan, String> + use<>, String> {
    let finder = finder(args, string(args, "find")?, true)?;
    let with = string(args, "replace")?.to_owned();
    // Checked now, as the replacement has to be a clean text too.
    let with = if finder.query().regex {
        if with.contains('\0') {
            return Err("the text holds a NUL character".to_owned());
        }
        with
    } else {
        clean(&with)?
    };
    let all = flag(args, "all")?.unwrap_or(false);
    let limit = number(args, "limit")?;
    Ok(move |text: &str| {
        let found = finder
            .find_all(text, &AtomicBool::new(false), |_| {})
            .unwrap_or_default();
        let found = found.matches;
        if found.is_empty() {
            return Ok(Plan {
                edits: Vec::new(),
                said: json!({ "replaced": 0 }).to_string(),
            });
        }
        if !all && found.len() != 1 {
            return Err(format!(
                "{} matches were found, and `all` is false: make `find` more exact, or pass all: true",
                found.len()
            ));
        }
        let count = limit.map_or(found.len(), |n| n.min(found.len()));
        let changes: Vec<(Range<usize>, String)> = found[..count]
            .iter()
            .map(|m| {
                let replacement = finder.replacement(text, m.clone(), &with);
                // A regular expression's replacement is cleaned after the
                // groups are in.
                let replacement = replacement.replace("\r\n", "\n").replace('\r', "\n");
                (m.clone(), replacement)
            })
            .collect();
        if changes.iter().any(|(_, r)| r.contains('\0')) {
            return Err("the text holds a NUL character".to_owned());
        }
        Ok(Plan {
            edits: edits_for(text, changes),
            said: json!({ "replaced": count }).to_string(),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::walk::apply;

    fn run(text: &str, edits: &[TextEdit]) -> String {
        apply(text, edits).unwrap_or_default()
    }

    #[test]
    fn edits_hold_only_what_differs() {
        let text = "hello world";
        let edits = edits_for(text, vec![(0..11, "hello brave world".to_owned())]);
        assert_eq!(
            edits,
            vec![TextEdit {
                at: 6,
                del: 0,
                ins: "brave ".to_owned()
            }]
        );
        assert_eq!(run(text, &edits), "hello brave world");
    }

    #[test]
    fn identical_replacement_makes_no_edit() {
        assert!(edits_for("abc", vec![(1..2, "b".to_owned())]).is_empty());
    }

    #[test]
    fn touching_edits_become_one_and_positions_count_utf16() {
        let text = "\u{1F600}a\u{4E2D}b";
        let edits = edits_for(text, vec![(4..5, "x".to_owned()), (5..8, "y".to_owned())]);
        assert_eq!(
            edits,
            vec![TextEdit {
                at: 2,
                del: 2,
                ins: "xy".to_owned()
            }]
        );
        assert_eq!(run(text, &edits), "\u{1F600}xyb");
    }

    #[test]
    fn many_edits_become_one() {
        let text = "a-".repeat(2_000);
        let changes: Vec<_> = (0..2_000)
            .map(|i| (i * 2..i * 2 + 1, "b".to_owned()))
            .collect();
        let edits = edits_for(&text, changes);
        assert_eq!(edits.len(), 1);
        assert_eq!(run(&text, &edits), "b-".repeat(2_000));
    }

    #[test]
    fn lines_read_and_search() {
        let text = "one\ntwo\n";
        let out = read(text, &json!({})).unwrap_or_default();
        assert_eq!(out, "[lines 1-3 of 3]\n1: one\n2: two\n3: \n");
        let out = search(text, &json!({ "query": "T" })).unwrap_or_default();
        assert_eq!(out, "[1 matches on 1 lines]\n2: two\n");
    }

    #[test]
    fn deleting_lines_takes_a_line_break_with_them() {
        let text = "a\nb\nc";
        let plan = plan_replace_lines(&json!({"start_line": 2, "end_line": 2, "text": ""}))
            .map(|f| f(text));
        let Ok(Ok(plan)) = plan else {
            panic!("no plan")
        };
        assert_eq!(run(text, &plan.edits), "a\nc");
        let plan = plan_replace_lines(&json!({"start_line": 3, "end_line": 3, "text": ""}))
            .map(|f| f(text));
        let Ok(Ok(plan)) = plan else {
            panic!("no plan")
        };
        assert_eq!(run(text, &plan.edits), "a\nb");
    }
}
