//! Levels of lists that were changed since the file was read: their `w:lvl`
//! elements in `numbering.xml` are patched in place.
//!
//! Only the children of a `w:lvl` that changed are written (number format,
//! text, start, restart, linked style, suffix, justification, indents); every
//! other child, other level and other definition stays as it was. A level
//! the file spells out in another definition (`numStyleLink`) or not at all
//! is not written: its change shows in the window but is lost on saving.
//! New lists (and with them new definitions) are written whole by
//! `list_elements` in the parent module.

use std::collections::HashSet;

use aster_writer::{Align, Document, ListLevel, Suffix};

use super::format_name;
use super::props::{PPR_ORDER, child_text, put, val};
use crate::xml_edit::{attribute, find_all, prefix_of, remove_attribute, set_attribute};

/// The children of `w:lvl` in the order the schema gives them.
const LVL_ORDER: &[&str] = &[
    "start",
    "numFmt",
    "lvlRestart",
    "pStyle",
    "isLgl",
    "suff",
    "lvlText",
    "lvlPicBulletId",
    "legacy",
    "lvlJc",
    "pPr",
    "rPr",
];

/// A level of a definition that is not what the file had: the definition,
/// the level, what it was and what it is.
pub struct LevelEdit<'a> {
    pub definition: u32,
    pub index: usize,
    pub was: &'a ListLevel,
    pub now: &'a ListLevel,
}

fn level_changes(a: &ListLevel, b: &ListLevel) -> bool {
    a.format != b.format
        || a.text != b.text
        || a.start != b.start
        || a.restart_after != b.restart_after
        || a.style != b.style
        || a.suffix != b.suffix
        || a.align != b.align
        || a.indent_left != b.indent_left
        || a.first_line != b.first_line
}

/// The levels of the lists the file had whose text, format, start, restart,
/// style, suffix, alignment or indents are not what they were.
pub fn edits<'a>(original: &'a Document, document: &'a Document) -> Vec<LevelEdit<'a>> {
    let mut seen: HashSet<(u32, usize)> = HashSet::new();
    let mut out = Vec::new();
    for list in &document.numbering.lists {
        let Some(was) = original.numbering.get(list.id) else {
            continue;
        };
        for (index, (was, now)) in was.levels.iter().zip(&list.levels).enumerate() {
            if level_changes(was, now) && seen.insert((list.definition, index)) {
                out.push(LevelEdit {
                    definition: list.definition,
                    index,
                    was,
                    now,
                });
            }
        }
    }
    out
}

/// `text` (a numbering part) with the changed levels written.
pub fn patch(text: &str, edits: &[LevelEdit<'_>]) -> String {
    let mut out = text.to_owned();
    for edit in edits {
        let Some(def) = find_all(&out, "abstractNum").into_iter().find(|s| {
            attribute(&out[s.start..s.end], "w:abstractNumId")
                .or_else(|| {
                    // Another prefix for the namespace.
                    let prefix = prefix_of(&out[s.start..s.end]);
                    attribute(&out[s.start..s.end], &format!("{prefix}abstractNumId"))
                })
                .and_then(|v| v.parse::<u32>().ok())
                == Some(edit.definition)
        }) else {
            continue;
        };
        let element = out[def.start..def.end].to_owned();
        let Some(lvl) = find_all(&element, "lvl").into_iter().find(|s| {
            let prefix = prefix_of(&element[s.start..s.end]);
            attribute(&element[s.start..s.end], &format!("{prefix}ilvl"))
                .and_then(|v| v.parse::<usize>().ok())
                == Some(edit.index)
        }) else {
            continue;
        };
        let patched = patch_level(&element[lvl.start..lvl.end], edit.was, edit.now);
        let element = format!("{}{patched}{}", &element[..lvl.start], &element[lvl.end..]);
        out = format!("{}{element}{}", &out[..def.start], &out[def.end..]);
    }
    out
}

fn patch_level(xml: &str, was: &ListLevel, now: &ListLevel) -> String {
    let w = prefix_of(xml);
    let mut e = xml.to_owned();
    if was.start != now.start {
        e = put(&e, LVL_ORDER, "start", &val(&w, "start", now.start));
    }
    if was.format != now.format {
        e = put(
            &e,
            LVL_ORDER,
            "numFmt",
            &val(&w, "numFmt", format_name(&now.format)),
        );
    }
    if was.restart_after != now.restart_after {
        let element = now
            .restart_after
            .map_or(String::new(), |n| val(&w, "lvlRestart", n));
        e = put(&e, LVL_ORDER, "lvlRestart", &element);
    }
    if was.style != now.style {
        let element = now
            .style
            .as_deref()
            .map_or(String::new(), |s| val(&w, "pStyle", s));
        e = put(&e, LVL_ORDER, "pStyle", &element);
    }
    if was.suffix != now.suffix {
        let element = match now.suffix {
            Suffix::Tab => String::new(),
            Suffix::Space => val(&w, "suff", "space"),
            Suffix::Nothing => val(&w, "suff", "nothing"),
        };
        e = put(&e, LVL_ORDER, "suff", &element);
    }
    if was.text != now.text {
        e = put(&e, LVL_ORDER, "lvlText", &val(&w, "lvlText", &now.text));
    }
    if was.align != now.align {
        let name = match now.align {
            Align::Center => "center",
            Align::Right => "right",
            _ => "left",
        };
        e = put(&e, LVL_ORDER, "lvlJc", &val(&w, "lvlJc", name));
    }
    if was.indent_left != now.indent_left || was.first_line != now.first_line {
        let ppr = child_text(&e, "pPr").map_or_else(|| format!("<{w}pPr></{w}pPr>"), str::to_owned);
        let mut ind = child_text(&ppr, "ind").map_or_else(|| format!("<{w}ind/>"), str::to_owned);
        for name in [
            "left",
            "start",
            "leftChars",
            "startChars",
            "hanging",
            "hangingChars",
            "firstLine",
            "firstLineChars",
        ] {
            ind = remove_attribute(&ind, &format!("{w}{name}"));
        }
        ind = set_attribute(&ind, &format!("{w}left"), &now.indent_left.to_string());
        ind = if now.first_line < 0 {
            set_attribute(&ind, &format!("{w}hanging"), &(-now.first_line).to_string())
        } else {
            set_attribute(&ind, &format!("{w}firstLine"), &now.first_line.to_string())
        };
        let ppr = put(&ppr, PPR_ORDER, "ind", &ind);
        e = put(&e, LVL_ORDER, "pPr", &ppr);
    }
    e
}
