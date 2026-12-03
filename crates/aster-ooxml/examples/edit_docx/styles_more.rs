//! The second half of the `--styles` mode of `edit_docx`.
//!
//! The style of the first paragraph that has a parent is given another
//! parent; a character style is made from the first run with direct
//! formatting and applied to the first word of the first paragraph with text;
//! two paragraphs outside tables are put on the "1 / 1.1 / 1.1.1" preset, the
//! second is demoted a level and level 2's text is changed. After saving,
//! [`verify`] compares what the file reads back as: the style formats, the
//! lists' levels, and the character style of every run.
//!
//! The summary says what was done:
//! `parent=<done|none> charstyle=<made|none> preset=<done|none> level=<done|none>`.

use aster_writer::edit::change_level;
use aster_writer::edit::char_style::{
    add_character_style, apply_character_style, character_style_format,
};
use aster_writer::edit::list_levels::{LevelPatch, MultilevelPreset, apply_preset, set_list_level};
use aster_writer::edit::style::{self, StylePatch};
use aster_writer::{Document, Inline, Pos, StyleKind};

pub struct Report {
    pub summary: String,
    /// The style whose parent was changed, and the character style made.
    pub styles: Vec<String>,
}

pub fn run(document: &mut Document) -> Report {
    let mut styles = Vec::new();
    let mut parent = "none";
    let candidate = document
        .styles
        .styles
        .iter()
        .filter(|s| {
            // Styles made earlier in this run are left out (see the report:
            // a style made from a paragraph with frame, border or shading
            // and then given another parent rewrites its paragraphs).
            s.kind == StyleKind::Paragraph
                && s.para.list.is_none()
                && !document.styles.edits.iter().any(|e| e.id == s.id && e.added)
                // Nor styles used in table cells: a table style's paragraph
                // layer cannot tell "no shading" from "not set" (see the
                // report).
                && !document.paragraphs().iter().any(|(path, p)| {
                    path.in_cell().is_some() && p.props.style.as_ref() == Some(&s.id)
                })
        })
        .find_map(|s| {
            let now = s.based_on.clone()?;
            // Styles with a list of their own are left out: a numPr without
            // a level takes the level of its parent in Word's reading.
            let choice = style::style_format(document, &s.id)?
                .based_on_choices
                .into_iter()
                .find(|c| {
                    c.id != now
                        && document
                            .styles
                            .get(&c.id)
                            .is_some_and(|p| p.para.list.is_none())
                })?;
            Some((s.id.clone(), choice.id))
        });
    if let Some((id, other)) = candidate {
        let patch = StylePatch {
            based_on: Some(Some(other)),
            ..StylePatch::default()
        };
        if matches!(style::modify_style(document, &id, &patch), Ok(true)) {
            parent = "done";
            styles.push(id.to_string());
        }
    }

    let mut charstyle = "none";
    let direct = document.paragraphs().into_iter().find_map(|(path, p)| {
        let at = p.runs.iter().position(|r| {
            !r.text.is_empty()
                && r.look != p.base
                && r.style.is_none()
                && matches!(r.kind, Inline::Text)
        })?;
        let start: usize = p.runs[..at].iter().map(|r| r.text.len()).sum();
        Some(Pos::new(path, start))
    });
    let word = document.paragraphs().into_iter().find_map(|(path, p)| {
        if path.in_cell().is_some() {
            return None;
        }
        let text = p.text();
        let start = text.find(char::is_alphanumeric)?;
        let end = text[start..]
            .find(|c: char| !c.is_alphanumeric())
            .map_or(text.len(), |n| start + n);
        Some((Pos::new(path.clone(), start), Pos::new(path, end)))
    });
    if let (Some(at), Some((from, to))) = (direct, word)
        && let Ok(id) = add_character_style(document, "Aster Edit Char", None, Some(&at))
        && apply_character_style(document, &from, &to, Some(&id)).is_ok()
    {
        charstyle = "made";
        styles.push(id.to_string());
    }

    let mut preset = "none";
    let mut level = "none";
    let items: Vec<Pos> = document
        .paragraphs()
        .into_iter()
        .filter(|(path, p)| path.in_cell().is_none() && !p.is_empty() && p.props.list.is_none())
        .take(2)
        .map(|(path, _)| Pos::new(path, 0))
        .collect();
    if let [a, b] = items.as_slice()
        && a.path.story == b.path.story
    {
        let first = apply_preset(document, a, a, MultilevelPreset::Legal);
        let second = apply_preset(document, b, b, MultilevelPreset::Legal);
        if matches!((first, second), (Ok(true), Ok(true))) {
            preset = "done";
            change_level(document, b, b, 1);
            let patch = LevelPatch {
                text: Some("%1-%2".to_owned()),
                ..LevelPatch::default()
            };
            if matches!(set_list_level(document, b, 1, &patch), Ok(true)) {
                level = "done";
            }
        }
    }
    Report {
        summary: format!("parent={parent} charstyle={charstyle} preset={preset} level={level}"),
        styles,
    }
}

/// What the saved file must read back as: the formats of the styles named in
/// `report`, every list's levels, and the character style of every run.
pub fn verify(report: &Report, document: &Document, back: &Document) -> Result<(), String> {
    for id in &report.styles {
        let (a, b) = (
            style::style_format(document, id),
            style::style_format(back, id),
        );
        if a != b {
            return Err(format!("style {id} reads back as {b:?}, not {a:?}"));
        }
        let (a, b) = (
            character_style_format(document, id),
            character_style_format(back, id),
        );
        if a != b {
            return Err(format!(
                "character style {id} reads back as {b:?}, not {a:?}"
            ));
        }
    }
    for list in &document.numbering.lists {
        match back.numbering.get(list.id) {
            Some(other) if other.levels == list.levels => {}
            _ => {
                return Err(format!(
                    "the levels of list {} read back differently",
                    list.id
                ));
            }
        }
    }
    // Per character, since runs with the same look are merged on reading.
    let runs = |d: &Document| -> Vec<Option<String>> {
        d.paragraphs()
            .iter()
            .flat_map(|(_, p)| {
                p.runs.iter().flat_map(|r| {
                    let style = r.style.as_ref().map(|s| s.to_string());
                    r.text.chars().map(move |_| style.clone())
                })
            })
            .collect()
    };
    let (a, b) = (runs(document), runs(back));
    if a != b {
        let at = a.iter().zip(&b).position(|(x, y)| x != y);
        return Err(format!(
            "the character styles read back differently ({} and {} characters; first difference at {at:?}: {:?} and {:?})",
            a.len(),
            b.len(),
            at.map(|i| &a[i]),
            at.map(|i| &b[i])
        ));
    }
    Ok(())
}
