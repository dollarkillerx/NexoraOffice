//! Changing the layout of a slide.
//!
//! A slide's placeholders are matched to the placeholders of the new layout
//! as PowerPoint does: the title to the title, content and body
//! placeholders to those of the new layout by index and then in order;
//! pictures, charts and tables only to their own kind; date, footer and
//! slide number placeholders stay where they are. A matched placeholder
//! takes the new layout's `type` and `idx`; if the user had not moved or
//! resized it (its frame is the old layout's), it takes the new layout's
//! frame, and a text that inherited its look from the old layout inherits
//! the new layout's levels instead (sizes, bullets, margins, fonts, where the
//! text itself does not set them). Placeholders left over are kept as they
//! are, unless they are empty and have no counterpart in the new layout
//! (no text, not a picture, table or chart, not a date, footer or slide
//! number): those are removed, as PowerPoint does; placeholders of the new
//! layout the slide lacks are added empty. The
//! shapes the slide inherits (the layout's and master's) and its inherited
//! background follow the new layout.
//!
//! What the saver sees: text that only inherits a different look is *not*
//! a changed text. The paragraph and run sources are rebased onto the new
//! inheritance, so their XML is written back as it was.

use std::sync::Arc;

use crate::{
    Layout, Levels, ParaSource, Paragraph, Placeholder, Run, RunSource, Shape, ShapeSource, Slide,
    TextBody,
};

/// The family a placeholder type belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Family {
    Title,
    /// Text content: `body`, `obj`, `subTitle`.
    Body,
    /// A kind of content of its own (`pic`, `chart`, `tbl` ...).
    Content,
    /// Date, footer, slide number.
    Footer,
}

fn family(placeholder: &Placeholder) -> Family {
    match placeholder.kind.as_str() {
        "title" | "ctrTitle" => Family::Title,
        "dt" | "ftr" | "sldNum" => Family::Footer,
        "body" | "obj" | "subTitle" => Family::Body,
        _ => Family::Content,
    }
}

/// For each placeholder of the slide (`slide`), which placeholder of the
/// new layout (`new`) it is matched to. Both lists are the placeholders'
/// kinds and indexes in drawing order.
pub fn match_placeholders(slide: &[Placeholder], new: &[Placeholder]) -> Vec<Option<usize>> {
    let mut used = vec![false; new.len()];
    let mut out: Vec<Option<usize>> = vec![None; slide.len()];
    let take = |out: &mut Vec<Option<usize>>,
                used: &mut Vec<bool>,
                i: usize,
                test: &dyn Fn(&Placeholder) -> bool| {
        if out[i].is_some() {
            return;
        }
        if let Some(j) = (0..new.len()).find(|&j| !used[j] && test(&new[j])) {
            used[j] = true;
            out[i] = Some(j);
        }
    };
    // The same type and index.
    for (i, own) in slide.iter().enumerate() {
        if family(own) == Family::Footer {
            continue;
        }
        take(&mut out, &mut used, i, &|n| {
            n.kind == own.kind && n.idx == own.idx
        });
    }
    // The same family: titles in order, text by index, then in order.
    for (i, own) in slide.iter().enumerate() {
        match family(own) {
            Family::Footer => {}
            Family::Title => take(&mut out, &mut used, i, &|n| family(n) == Family::Title),
            Family::Body => {
                if own.idx.is_some_and(|idx| idx != 0) {
                    take(&mut out, &mut used, i, &|n| {
                        family(n) == Family::Body && n.idx == own.idx
                    });
                }
            }
            Family::Content => take(&mut out, &mut used, i, &|n| n.kind == own.kind),
        }
    }
    for (i, own) in slide.iter().enumerate() {
        if family(own) == Family::Body {
            take(&mut out, &mut used, i, &|n| family(n) == Family::Body);
        }
    }
    out
}

/// Put `slide` on layout number `new_index`, `new` (`old` is the layout it
/// was on, when known). Returns whether anything changed. Shape indexes
/// change: the inherited shapes come first.
pub fn set_layout(slide: &mut Slide, old: Option<&Layout>, new: &Layout, new_index: usize) -> bool {
    if slide.layout == Some(new_index) {
        return false;
    }
    let old_placeholders: Vec<&Shape> = old
        .map(|layout| {
            layout
                .slide
                .shapes
                .iter()
                .filter(|s| !s.inherited && s.placeholder.is_some())
                .collect()
        })
        .unwrap_or_default();
    let new_placeholders: Vec<&Shape> = new
        .slide
        .shapes
        .iter()
        .filter(|s| !s.inherited && s.placeholder.is_some())
        .collect();
    let own: Vec<usize> = slide
        .shapes
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.inherited && s.placeholder.is_some())
        .map(|(i, _)| i)
        .collect();
    let kinds_of = |shapes: &[&Shape]| -> Vec<Placeholder> {
        shapes
            .iter()
            .filter_map(|s| s.placeholder.clone())
            .collect()
    };
    let slide_kinds: Vec<Placeholder> = own
        .iter()
        .filter_map(|&i| slide.shapes[i].placeholder.clone())
        .collect();
    let matched = match_placeholders(&slide_kinds, &kinds_of(&new_placeholders));
    let old_kinds = kinds_of(&old_placeholders);

    let mut taken = vec![false; new_placeholders.len()];
    for (&index, found) in own.iter().zip(&matched) {
        let Some(found) = *found else { continue };
        taken[found] = true;
        let target = new_placeholders[found];
        let shape = &mut slide.shapes[index];
        // The old layout's placeholder this one stood for.
        let own_kind = shape.placeholder.clone().expect("a placeholder");
        let old_match = match_placeholders(std::slice::from_ref(&own_kind), &old_kinds)
            .first()
            .copied()
            .flatten()
            .map(|j| old_placeholders[j]);
        let unmoved = old_match.is_some_and(|o| o.frame == shape.frame);
        let inherits_look = old_match.is_some_and(|o| match (&shape.text, &o.text) {
            (Some(a), Some(b)) => a.levels == b.levels,
            (None, _) => true,
            _ => false,
        });
        shape.placeholder = target.placeholder.clone();
        shape.role = target.role;
        if unmoved {
            shape.frame = target.frame;
        }
        // A fill and an outline the shape did not set itself (they are the
        // old layout's) are the new layout's now; what was read follows, so
        // that the saver sees no change.
        if let Some(old_shape) = old_match {
            let (fill, line) = (shape.fill.clone(), shape.line);
            let (same_fill, same_line) = shape.source.as_ref().map_or((false, false), |s| {
                (s.look.fill == fill, s.look.line == line)
            });
            if same_fill && fill == old_shape.fill {
                shape.fill = target.fill.clone();
                if let Some(source) = shape.source.as_mut() {
                    source.look.fill = target.fill.clone();
                }
            }
            if same_line && line == old_shape.line {
                shape.line = target.line;
                if let Some(source) = shape.source.as_mut() {
                    source.look.line = target.line;
                }
            }
        }
        if inherits_look
            && let (Some(body), Some(new_body)) = (shape.text.as_mut(), target.text.as_ref())
        {
            let old_body = old_match.and_then(|o| o.text.as_ref());
            let anchor_was = body.anchor;
            take_look(body, old_body, new_body);
            if let Some(source) = shape.source.as_mut() {
                rebase(body, source);
                // An anchor the text did not set itself follows the layout.
                if let Some(read) = source.body.as_mut()
                    && read.anchor == anchor_was
                {
                    read.anchor = body.anchor;
                }
            }
        }
    }
    // Empty placeholders without a counterpart in the new layout go.
    let mut gone: Vec<usize> = own
        .iter()
        .zip(&matched)
        .filter(|&(&i, found)| found.is_none() && removable_when_unmatched(&slide.shapes[i]))
        .map(|(&i, _)| i)
        .collect();
    gone.sort_unstable();
    for &i in gone.iter().rev() {
        slide.shapes.remove(i);
    }
    // Placeholders the slide lacks.
    for (shape, taken) in new_placeholders.iter().zip(&taken) {
        if !taken {
            slide.shapes.push((*shape).clone());
        }
    }
    // The date, footer and slide number follow the new layout's: the same
    // kind of placeholder, at the place it is there unless it was moved.
    for shape in slide.shapes.iter_mut().filter(|s| !s.inherited) {
        let Some(kind) = shape.placeholder.as_ref().map(|p| p.kind.clone()) else {
            continue;
        };
        if !matches!(kind.as_str(), "dt" | "ftr" | "sldNum") {
            continue;
        }
        let Some(target) = new
            .footers
            .iter()
            .find(|f| f.placeholder.as_ref().is_some_and(|p| p.kind == kind))
        else {
            continue;
        };
        let old_frame = old
            .and_then(|o| {
                o.footers
                    .iter()
                    .find(|f| f.placeholder.as_ref().is_some_and(|p| p.kind == kind))
            })
            .map(|f| f.frame);
        if old_frame.is_none_or(|f| f == shape.frame) {
            shape.frame = target.frame;
        }
        shape.placeholder = target.placeholder.clone();
    }
    // What is inherited follows the new layout (unless the slide hides
    // the background graphics).
    let inherited: Vec<Shape> = if slide.hide_background_graphics {
        Vec::new()
    } else {
        new.slide
            .shapes
            .iter()
            .filter(|s| s.inherited)
            .cloned()
            .collect()
    };
    slide.shapes.retain(|s| !s.inherited);
    slide.shapes.splice(0..0, inherited);
    if !slide.background_own {
        slide.background = new.slide.background.clone();
    }
    slide.look = new.slide.look.clone();
    slide.layout = Some(new_index);
    true
}

/// Whether a placeholder that has no counterpart in the new layout is
/// dropped: it is a title or text placeholder with no text in it.
fn removable_when_unmatched(shape: &Shape) -> bool {
    let Some(placeholder) = shape.placeholder.as_ref() else {
        return false;
    };
    matches!(family(placeholder), Family::Title | Family::Body)
        && shape.picture.is_none()
        && shape.table.is_none()
        && shape.chart.is_none()
        && shape.text.as_ref().is_none_or(|t| {
            t.paragraphs
                .iter()
                .all(|p| p.runs.iter().all(|r| r.text.is_empty()))
        })
}

/// A text that inherited its look from `old_body` takes `new_body`'s.
fn take_look(body: &mut TextBody, old_body: Option<&TextBody>, new_body: &TextBody) {
    let new_levels: Arc<Levels> = new_body.level_looks();
    let old_levels: Option<Arc<Levels>> = old_body.map(TextBody::level_looks);
    if let Some(old) = old_body {
        if body.insets == old.insets {
            body.insets = new_body.insets;
        }
        if body.anchor == old.anchor {
            body.anchor = new_body.anchor;
        }
        if body.wrap == old.wrap {
            body.wrap = new_body.wrap;
        }
    }
    for paragraph in &mut body.paragraphs {
        let level = usize::from(paragraph.level.min(8));
        // Faces the text did not set itself: those the old levels gave.
        let from = old_levels.as_ref().map(|l| &l[level]);
        let to = &new_levels[level];
        for run in paragraph.runs.iter_mut().chain([&mut paragraph.end]) {
            if from.is_some_and(|f| run.font == f.font) {
                run.font = to.font.clone();
            }
            if from.is_some_and(|f| run.east_asian_font == f.east_asian_font) {
                run.east_asian_font = to.east_asian_font.clone();
            }
        }
        paragraph.set_level(paragraph.level, &new_levels);
    }
    body.levels = Some(new_levels);
    body.renumber();
}

/// Take what the paragraphs and runs look like now as what was read: they
/// changed only because what they inherit did.
fn rebase(body: &mut TextBody, source: &mut ShapeSource) {
    fn plain(run: &Run) -> Run {
        Run {
            source: None,
            ..run.clone()
        }
    }
    for paragraph in &mut body.paragraphs {
        let Some(old) = paragraph.source.clone() else {
            continue;
        };
        for run in paragraph.runs.iter_mut().chain([&mut paragraph.end]) {
            if let Some(old_run) = run.source.clone() {
                run.source = Some(Arc::new(RunSource {
                    original: plain(run),
                    ..(*old_run).clone()
                }));
            }
        }
        let original = Paragraph {
            runs: paragraph.runs.iter().map(plain).collect(),
            end: plain(&paragraph.end),
            source: None,
            ..paragraph.clone()
        };
        paragraph.source = Some(Arc::new(ParaSource {
            original,
            ..(*old).clone()
        }));
    }
    source.paragraphs = body
        .paragraphs
        .iter()
        .filter_map(|p| p.source.clone())
        .collect();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Anchor, BodyLook, Fill, Frame, Geometry, LookSource, Role};

    fn ph(kind: &str, idx: Option<u32>) -> Placeholder {
        Placeholder {
            kind: kind.to_owned(),
            idx,
        }
    }

    #[test]
    fn titles_and_content_are_matched_by_family_and_index() {
        let slide = [ph("ctrTitle", None), ph("subTitle", Some(1))];
        let new = [ph("title", None), ph("body", Some(1))];
        assert_eq!(match_placeholders(&slide, &new), vec![Some(0), Some(1)]);
        // The index wins over the order.
        let slide = [ph("body", Some(2)), ph("body", Some(1))];
        let new = [ph("body", Some(1)), ph("body", Some(2))];
        assert_eq!(match_placeholders(&slide, &new), vec![Some(1), Some(0)]);
        // Leftovers: a picture only matches a picture, footers none.
        let slide = [ph("pic", Some(3)), ph("ftr", Some(11)), ph("body", Some(1))];
        let new = [ph("body", Some(1))];
        assert_eq!(match_placeholders(&slide, &new), vec![None, None, Some(0)]);
    }

    fn placeholder(fill: Option<Fill>, anchor: Anchor) -> Shape {
        let mut shape = Shape::new(Frame::new(0, 0, 100, 100), Geometry::Rect, Role::Title);
        shape.placeholder = Some(ph("title", None));
        shape.fill = fill;
        let mut body = TextBody {
            anchor,
            ..TextBody::default()
        };
        body.ensure_paragraph();
        shape.text = Some(body);
        shape
    }

    fn layout_of(shape: Shape) -> Layout {
        Layout {
            name: "x".into(),
            part: "x".into(),
            slide: Slide {
                shapes: vec![shape],
                ..Default::default()
            },
            kind: None,
            footers: Vec::new(),
            hf: Default::default(),
        }
    }

    /// A fill and an anchor the placeholder of a slide takes from its layout
    /// follow a new layout and, as what was read, so that the saver sees no
    /// change; a fill the slide sets itself stays.
    #[test]
    fn a_placeholder_follows_the_new_layouts_fill_and_anchor_unless_it_set_its_own() {
        let red = Some(Fill::Solid([255, 0, 0, 255]));
        let blue = Some(Fill::Solid([0, 0, 255, 255]));
        let old = layout_of(placeholder(red.clone(), Anchor::Top));
        let new = layout_of(placeholder(blue.clone(), Anchor::Bottom));
        let mut shape = placeholder(red.clone(), Anchor::Top);
        shape.source = Some(ShapeSource {
            look: LookSource {
                fill: red.clone(),
                ..Default::default()
            },
            body: shape.text.as_ref().map(BodyLook::of),
            ..Default::default()
        });
        let mut slide = Slide {
            shapes: vec![shape.clone()],
            layout: Some(0),
            ..Default::default()
        };
        assert!(set_layout(&mut slide, Some(&old), &new, 1));
        let moved = &slide.shapes[0];
        assert_eq!(moved.fill, blue);
        assert_eq!(moved.text.as_ref().unwrap().anchor, Anchor::Bottom);
        let source = moved.source.as_ref().unwrap();
        assert_eq!(source.look.fill, blue, "what was read follows");
        assert_eq!(source.body.unwrap().anchor, Anchor::Bottom);
        // A fill of its own (not the old layout's) stays.
        let mut own = shape;
        own.fill = Some(Fill::Solid([1, 2, 3, 255]));
        let mut slide = Slide {
            shapes: vec![own.clone()],
            layout: Some(0),
            ..Default::default()
        };
        assert!(set_layout(&mut slide, Some(&old), &new, 1));
        assert_eq!(slide.shapes[0].fill, own.fill);
        assert_eq!(slide.shapes[0].source.as_ref().unwrap().look.fill, red);
    }

    /// The footer placeholders follow the new layout's place and index, but
    /// one the user moved stays where it is.
    #[test]
    fn the_date_and_footer_follow_the_new_layout() {
        let footer = |frame: Frame, idx: u32| {
            let mut shape = Shape::new(frame, Geometry::Rect, Role::Footer);
            shape.placeholder = Some(ph("ftr", Some(idx)));
            shape
        };
        let mut old = layout_of(placeholder(None, Anchor::Top));
        old.footers = vec![footer(Frame::new(0, 900, 300, 50), 11)];
        let mut new = layout_of(placeholder(None, Anchor::Top));
        new.footers = vec![footer(Frame::new(400, 800, 500, 60), 12)];
        let mut slide = Slide {
            shapes: vec![
                placeholder(None, Anchor::Top),
                footer(Frame::new(0, 900, 300, 50), 11),
            ],
            layout: Some(0),
            ..Default::default()
        };
        assert!(set_layout(&mut slide, Some(&old), &new, 1));
        assert_eq!(slide.shapes[1].frame, Frame::new(400, 800, 500, 60));
        assert_eq!(slide.shapes[1].placeholder.as_ref().unwrap().idx, Some(12));
        // A moved one keeps its place, and still follows the index.
        let mut slide = Slide {
            shapes: vec![
                placeholder(None, Anchor::Top),
                footer(Frame::new(5, 5, 300, 50), 11),
            ],
            layout: Some(0),
            ..Default::default()
        };
        assert!(set_layout(&mut slide, Some(&old), &new, 1));
        assert_eq!(slide.shapes[1].frame, Frame::new(5, 5, 300, 50));
        assert_eq!(slide.shapes[1].placeholder.as_ref().unwrap().idx, Some(12));
    }
}
