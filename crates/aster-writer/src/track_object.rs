//! Whether a tracked change is about an object (a picture, a text box, a
//! shape, a group or a chart) and not about text, for the status text and the
//! list of changes: "picture deleted" instead of "text deleted".

use crate::track::{ChangeInfo, ChangeKind};
use crate::{Annotation, Document, Drawing, DrawingContent, Graphic, Inline, Paragraph, Run};

/// What kind of object a tracked change is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectKind {
    Picture,
    TextBox,
    Shape,
    Group,
    Chart,
    /// A drawing this version does not draw (a diagram, an embedded object),
    /// or a change about objects of different kinds.
    Other,
}

fn kind_of(drawing: &Drawing) -> ObjectKind {
    match &drawing.content {
        DrawingContent::Picture(_) => ObjectKind::Picture,
        DrawingContent::TextBox(_) => ObjectKind::TextBox,
        DrawingContent::Graphic(Graphic::Shape(_)) => ObjectKind::Shape,
        DrawingContent::Graphic(Graphic::Group { .. }) => ObjectKind::Group,
        DrawingContent::Graphic(Graphic::Chart(_)) => ObjectKind::Chart,
        DrawingContent::Other(_) => ObjectKind::Other,
    }
}

/// The kind of object the runs are, when every run that shows anything is a
/// drawing; `None` when there is text among them or nothing at all.
fn objects_only<'a>(runs: impl Iterator<Item = &'a Run>) -> Option<ObjectKind> {
    let mut found: Option<ObjectKind> = None;
    for run in runs {
        match &run.kind {
            // Nothing that shows.
            Inline::Marker => continue,
            Inline::Drawing(drawing) => {
                let kind = kind_of(drawing);
                found = Some(match found {
                    Some(seen) if seen != kind => ObjectKind::Other,
                    _ => kind,
                });
            }
            _ if run.text.is_empty() => continue,
            _ => return None,
        }
    }
    found
}

fn in_range(p: &Paragraph, from: usize, to: usize) -> Vec<&Run> {
    let mut at = 0;
    let mut out = Vec::new();
    for run in &p.runs {
        let end = at + run.text.len();
        if !run.text.is_empty() && at < to && from < end {
            out.push(run);
        }
        at = end;
    }
    out
}

/// What kind of object `change` is about: `Some` for an insertion that
/// covers only objects and for a deletion of only objects, `None` for text
/// and for every other kind of change.
pub fn change_object(doc: &Document, change: &ChangeInfo) -> Option<ObjectKind> {
    if change.start.path != change.end.path {
        return None;
    }
    let p = doc.paragraph(&change.start.path)?;
    match change.kind {
        ChangeKind::Inserted => {
            objects_only(in_range(p, change.start.offset, change.end.offset).into_iter())
        }
        ChangeKind::Deleted => {
            // The deletion's marker sits at the place the entry names.
            let mut at = 0;
            for run in &p.runs {
                if at == change.start.offset
                    && let Some(Annotation::Deleted(deleted)) = &run.annotation
                    && Some(&deleted.change.author) == change.author.as_ref()
                    && deleted.change.date == change.date
                {
                    return objects_only(deleted.runs.iter());
                }
                at += run.text.len();
            }
            None
        }
        _ => None,
    }
}
