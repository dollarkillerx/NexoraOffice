//! Recording changes of formatting while tracking: what a formatting
//! operation changed is written down as the look and properties the text and
//! paragraphs had before ([`crate::track::RunWas`], [`crate::track::ParaWas`]),
//! the way `w:rPrChange` and `w:pPrChange` hold them in a file.
//!
//! The operations themselves (bold, alignment, styles, lists, ...) are the
//! ordinary functions of [`crate::edit`]; [`format`] runs one of them on the
//! document and compares what the paragraphs of its range were with what
//! they are, so no operation needs to know about tracking.
//!
//! - A run whose look or character style changed gets [`RunWas`] with the
//!   look before. A second change by the same reviewer to a run that
//!   already has their record keeps the original "before"; a record by
//!   somebody else is replaced (a file has one record for a run).
//! - A paragraph whose properties (alignment, indents, spacing, line
//!   spacing, list, style, page break before, ...) or mark changed gets
//!   [`ParaWas`] the same way, and [`ParaChanges::formatting`] is set (it is
//!   also set when only runs changed).
//! - Text the same reviewer inserted while tracking, and a paragraph made
//!   wholly of such text, is not recorded: it has no "before".
//! - Runs that the operation changed only because the paragraph's style
//!   changed (their look follows the paragraph's base look) are part of the
//!   paragraph's change.

use std::sync::Arc;

use crate::track::{Annotation, ParaWas, Reviewer, RunWas};
use crate::{Document, ParaProps, Paragraph, Path, Pos, RunLook};

use super::record::Tracker;
use super::{ends, merge_runs, paths_between};

/// What a paragraph was before an operation.
struct Before {
    props: ParaProps,
    mark: RunLook,
    base: RunLook,
    /// Each run with text: start, end, look, character style.
    runs: Vec<(usize, usize, RunLook, Option<Arc<str>>)>,
}

fn snapshot(p: &Paragraph) -> Before {
    let mut runs = Vec::new();
    let mut at = 0;
    for run in &p.runs {
        let end = at + run.text.len();
        if !run.text.is_empty() {
            runs.push((at, end, run.look.clone(), run.style.clone()));
        }
        at = end;
    }
    Before {
        props: p.props.clone(),
        mark: p.mark.clone(),
        base: p.base.clone(),
        runs,
    }
}

fn mine(who: &Reviewer, change: &Option<Arc<crate::track::Change>>) -> bool {
    change.as_ref().is_some_and(|c| c.author == who.author)
}

/// The paragraph is all the reviewer's own insertion: its mark and all of
/// its text (an empty paragraph with their mark is).
fn all_mine(p: &Paragraph, who: &Reviewer) -> bool {
    let own = |c: &Arc<crate::track::Change>| c.author == who.author;
    p.changes.inserted_mark.as_ref().is_some_and(own)
        && p.runs.iter().all(|run| {
            run.text.is_empty()
                || matches!(&run.annotation, Some(Annotation::Inserted(c)) if own(c))
        })
}

/// Carry out `change`, an ordinary formatting operation on the text from
/// `from` to `to`, and with `who` record what it changed as tracked
/// formatting changes. With `None` it is just `change`.
///
/// The operation must keep the paragraphs as they are (not split, join or
/// remove any); one that does is not recorded.
pub fn format(
    doc: &mut Document,
    who: Option<&Reviewer>,
    from: &Pos,
    to: &Pos,
    change: impl FnOnce(&mut Document),
) {
    let Some(who) = who else {
        change(doc);
        return;
    };
    let Some((f, t)) = ends(doc, from, to) else {
        change(doc);
        return;
    };
    let paths: Vec<Path> = paths_between(doc, &f.path, &t.path);
    let before: Vec<Option<Before>> = paths
        .iter()
        .map(|path| doc.paragraph(path).map(snapshot))
        .collect();
    let count = paths.len();
    change(doc);
    if paths_between(doc, &f.path, &t.path).len() != count {
        return;
    }
    let mut tracker = Tracker::new(doc, who);
    for (path, was) in paths.iter().zip(before) {
        let Some(was) = was else { continue };
        let Some(current) = doc.paragraph(path) else {
            continue;
        };
        if all_mine(current, who) || !differs(current, &was) {
            continue;
        }
        if let Some(p) = doc.paragraph_mut(path) {
            record(p, &was, who, &mut tracker);
        }
    }
}

/// Anything of the paragraph's formatting is not what it was.
fn differs(p: &Paragraph, was: &Before) -> bool {
    p.props != was.props
        || p.mark != was.mark
        || p.base != was.base
        || run_changes(p, was).next().is_some()
}

/// The runs of `p` (by index) whose look or style is not what it was.
fn run_changes<'a>(p: &'a Paragraph, was: &'a Before) -> impl Iterator<Item = usize> + 'a {
    let follows_style = p.base != was.base;
    let mut at = 0;
    p.runs.iter().enumerate().filter_map(move |(i, run)| {
        let start = at;
        at += run.text.len();
        if follows_style || run.text.is_empty() {
            return None;
        }
        let old = was
            .runs
            .iter()
            .find(|(a, b, _, _)| *a <= start && start < *b)?;
        (run.look != old.2 || run.style != old.3).then_some(i)
    })
}

fn record(p: &mut Paragraph, was: &Before, who: &Reviewer, tracker: &mut Tracker<'_>) {
    let change = tracker.change();
    let changed_runs: Vec<usize> = run_changes(p, was).collect();
    // The "before" of each run to be recorded, by offset in the old paragraph.
    let mut at = 0;
    let mut starts = Vec::with_capacity(p.runs.len());
    for run in &p.runs {
        starts.push(at);
        at += run.text.len();
    }
    let mut recorded = false;
    for i in changed_runs {
        let own_insertion = matches!(&p.runs[i].annotation,
            Some(Annotation::Inserted(c)) if c.author == who.author);
        if own_insertion || mine(who, &p.runs[i].was.as_ref().and_then(|w| w.change.clone())) {
            continue;
        }
        let Some(old) = was
            .runs
            .iter()
            .find(|(a, b, _, _)| *a <= starts[i] && starts[i] < *b)
        else {
            continue;
        };
        p.runs[i].was = Some(Arc::new(RunWas {
            look: old.2.clone(),
            style: old.3.clone(),
            change: Some(change.clone()),
        }));
        recorded = true;
    }
    let props_changed = p.props != was.props;
    let mark_changed = p.mark != was.mark;
    if props_changed || mark_changed {
        let existing = p
            .changes
            .was
            .as_deref()
            .filter(|w| mine(who, &w.change) || mine(who, &w.mark_change));
        let mut next = ParaWas {
            props: existing.and_then(|w| w.props.clone()),
            mark: existing.and_then(|w| w.mark.clone()),
            change: existing.and_then(|w| w.change.clone()),
            mark_change: existing.and_then(|w| w.mark_change.clone()),
        };
        if props_changed && next.props.is_none() {
            next.props = Some(was.props.clone());
            next.change = Some(change.clone());
        }
        if mark_changed && next.mark.is_none() {
            next.mark = Some(was.mark.clone());
            next.mark_change = Some(tracker.change());
        }
        p.changes.was = Some(Arc::new(next));
        recorded = true;
    }
    // Runs of an earlier record by the reviewer, or none: the paragraph has
    // a formatting change if it has a record.
    if recorded || p.changes.formatting {
        p.changes.formatting = true;
    }
    merge_runs(p);
}
