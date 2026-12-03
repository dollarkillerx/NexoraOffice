//! Clear formatting: the text goes back to what its styles give.

use super::{ends, merge_runs, paths_between, split_run, style_base};
use crate::{Document, ParaFields, Paragraph, Pos, RunFields, RunLook};

/// What a run with character style `style` looks like with no direct
/// formatting in a paragraph whose base look is `base`.
fn plain_look(styles: &crate::StyleSheet, base: &RunLook, style: Option<&str>) -> RunLook {
    let mut look = base.clone();
    if let Some(s) = style.and_then(|s| styles.get(s)) {
        RunFields::copy(s.own_run, &s.run, &mut look);
    }
    look
}

/// Take the direct character formatting off the text from `from` to `to`
/// (font, size, bold, italic, underline, strike, colour, highlight, scripts,
/// caps, spacing, position, hidden) and the character style (as Word's
/// Ctrl+Space does): it goes back to what the paragraph style gives. Links, notes, drawings,
/// comments and tracked changes stay. A paragraph wholly inside a range that
/// is not a caret also loses its direct alignment, indents (the indents of
/// its list stay), spacing, line spacing and tab stops, and its mark's look;
/// its style and its list stay. Returns whether anything changed.
pub fn clear_formatting(doc: &mut Document, from: &Pos, to: &Pos) -> bool {
    let Some((f, t)) = ends(doc, from, to) else {
        return false;
    };
    let caret = f == t;
    let mut changed = false;
    for path in paths_between(doc, &f.path, &t.path) {
        let Some(p) = doc.paragraph(&path) else {
            continue;
        };
        let len = p.len();
        let a = if path == f.path { f.offset } else { 0 };
        let b = if path == t.path { t.offset } else { len };
        let whole = !caret && a == 0 && b == len;
        let styles = doc.styles.clone();
        let layer = super::cell_layer_of(doc, &path);
        let (style_props, _) = style_base(&styles, layer.as_deref(), p.props.style.as_deref());
        // Like Word's Ctrl+Space, the character style goes too: the text
        // goes back to what the paragraph style alone gives.
        let plain = plain_look(&styles, &p.base, None);
        // The mark keeps what its character style gives it.
        let mark_style = p.source.as_ref().and_then(|s| s.mark_style.as_deref());
        let mark_plain = plain_look(&styles, &p.base, mark_style);
        let runs_differ = a < b && range_differs(p, a, b, &plain);
        let mark_differs = (whole || (caret && p.is_empty())) && p.mark != mark_plain;
        let props_differ = whole && {
            let mut after = p.props.clone();
            reset_paragraph(&mut after, &style_props);
            after != p.props
        };
        if !runs_differ && !mark_differs && !props_differ {
            continue;
        }
        let Some(p) = doc.paragraph_mut(&path) else {
            continue;
        };
        if runs_differ {
            split_run(p, b);
            split_run(p, a);
            let mut start = 0;
            for run in &mut p.runs {
                let end = start + run.text.len();
                if !run.text.is_empty() && start >= a && end <= b {
                    run.look = plain.clone();
                    run.style = None;
                }
                start = end;
            }
            merge_runs(p);
        }
        if mark_differs {
            p.mark = mark_plain;
        }
        if props_differ {
            reset_paragraph(&mut p.props, &style_props);
        }
        changed = true;
    }
    if changed {
        doc.renumber();
    }
    changed
}

fn range_differs(p: &Paragraph, a: usize, b: usize, plain: &RunLook) -> bool {
    let mut start = 0;
    for run in &p.runs {
        let end = start + run.text.len();
        if !run.text.is_empty()
            && start < b
            && end > a
            && (run.look != *plain || run.style.is_some())
        {
            return true;
        }
        start = end;
    }
    false
}

/// The paragraph formatting a whole-paragraph clear takes away.
fn reset_paragraph(props: &mut crate::ParaProps, style: &crate::ParaProps) {
    let mut fields = ParaFields::ALIGN
        .union(ParaFields::RIGHT)
        .union(ParaFields::BEFORE)
        .union(ParaFields::AFTER)
        .union(ParaFields::LINE)
        .union(ParaFields::TABS);
    if props.list.is_none() {
        fields = fields.union(ParaFields::LEFT).union(ParaFields::FIRST);
    }
    ParaFields::copy(fields, style, props);
}
