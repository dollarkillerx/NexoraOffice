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
//! inheritance (what was read gets the same change the text gets), so their
//! XML is written back as it was; text the user had edited before still
//! differs from what was read and is written.

use std::collections::HashMap;
use std::sync::Arc;

use crate::clip::{as_new_shape, can_write_as_new};
use crate::{
    Layout, LevelLook, Levels, ParaSource, Paragraph, Placeholder, Run, RunSource, Shape,
    ShapeSource, Slide, TextBody,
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
    set_layout_as(slide, old, new, new_index, false)
}

/// [`set_layout`], and with `detach` the text placeholders that keep their
/// text without a counterpart in the new layout become text boxes with the
/// look they had on screen. As placeholders they stay what they were, but a
/// saved file gives them the look of their kind in the new layout (or the
/// master), not the one shown; a program that wants the file to show what
/// the slide showed (the web server, which saves every version) detaches.
pub fn set_layout_as(
    slide: &mut Slide,
    old: Option<&Layout>,
    new: &Layout,
    new_index: usize,
    detach: bool,
) -> bool {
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
            take_look(body, old_body, new_body, shape.source.as_mut());
            if let Some(source) = shape.source.as_mut() {
                // An anchor the text did not set itself follows the layout.
                if let Some(read) = source.body.as_mut()
                    && read.anchor == anchor_was
                {
                    read.anchor = body.anchor;
                }
            }
        }
    }
    // Text placeholders that keep their text without a counterpart in the
    // new layout stop inheriting (see `set_layout_as`).
    for (&i, found) in own.iter().zip(&matched).filter(|_| detach) {
        let shape = &slide.shapes[i];
        let text_kind = shape
            .placeholder
            .as_ref()
            .is_some_and(|p| matches!(family(p), Family::Title | Family::Body));
        if found.is_none()
            && text_kind
            && !removable_when_unmatched(shape)
            && can_write_as_new(shape)
        {
            slide.shapes[i] = as_new_shape(shape);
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
            // The layout's own element is not one of the slide's: the new
            // placeholder is written as a new shape, whatever index the
            // layout's shape had in its part.
            let mut added = (*shape).clone();
            added.source = None;
            slide.shapes.push(added);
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
///
/// What the text was set to (or edited to) stays: only a look the text
/// does not set itself, and that is still the one it was read with or the
/// old level's, follows. What was read (`source`) follows the same way, so
/// that the saver compares the text with what the file says under the new
/// layout: an edit made before the layout changed is still an edit.
fn take_look(
    body: &mut TextBody,
    old_body: Option<&TextBody>,
    new_body: &TextBody,
    source: Option<&mut ShapeSource>,
) {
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
        let from = old_levels.as_ref().map(|l| &l[level]);
        let to = &new_levels[level];
        let own = paragraph.source.clone();
        follow_paragraph(
            paragraph,
            own.as_deref(),
            own.as_deref().map(|s| &s.original),
            from,
            to,
        );
        for run in paragraph.runs.iter_mut().chain([&mut paragraph.end]) {
            let own = run.source.clone();
            follow_run(
                run,
                own.as_deref(),
                own.as_deref().map(|s| &s.original),
                from,
                to,
            );
        }
        paragraph.end_size = paragraph.end.size;
    }
    if let Some(source) = source {
        let mut rebaser = Rebaser {
            old: old_levels,
            new: new_levels.clone(),
            paragraphs: HashMap::new(),
            runs: HashMap::new(),
        };
        rebaser.shape(body, source);
    }
    body.levels = Some(new_levels);
    body.renumber();
}

/// Whether a look moves to the new level's: the text does not set it
/// itself, and it is the one it was read with (`read`, when known) or the
/// old level's (`inherited`, when known).
fn takes<T: PartialEq>(own: bool, value: &T, read: Option<&T>, inherited: Option<&T>) -> bool {
    !own && (read.is_none_or(|r| r == value) || inherited.is_none_or(|i| i == value))
}

/// A paragraph's looks that it does not set itself follow the new level.
/// `read` is the paragraph as read, when there is one.
fn follow_paragraph(
    paragraph: &mut Paragraph,
    own: Option<&ParaSource>,
    read: Option<&Paragraph>,
    from: Option<&LevelLook>,
    to: &LevelLook,
) {
    macro_rules! take {
        ($field:ident, $own:ident, $look:ident) => {
            if takes(
                own.is_some_and(|s| s.$own),
                &paragraph.$field,
                read.map(|r| &r.$field),
                from.map(|f| &f.$look),
            ) {
                paragraph.$field = to.$look.clone();
            }
        };
    }
    take!(align, own_align, align);
    take!(list, own_list, list);
    take!(bullet_look, own_list, bullet);
    take!(margin, own_margin, margin);
    take!(indent, own_indent, indent);
    take!(line_spacing, own_line, line_spacing);
    take!(space_before, own_before, space_before);
    take!(space_after, own_after, space_after);
}

/// A run's looks that it does not set itself follow the new level; its
/// faces follow when they were the old level's.
fn follow_run(
    run: &mut Run,
    own: Option<&RunSource>,
    read: Option<&Run>,
    from: Option<&LevelLook>,
    to: &LevelLook,
) {
    macro_rules! take {
        ($field:ident, $own:ident) => {
            if takes(
                own.is_some_and(|s| s.$own),
                &run.$field,
                read.map(|r| &r.$field),
                from.map(|f| &f.$field),
            ) {
                run.$field = to.$field.clone();
            }
        };
    }
    take!(size, own_size);
    take!(bold, own_bold);
    take!(italic, own_italic);
    take!(color, own_color);
    if from.is_some_and(|f| run.font == f.font) {
        run.font = to.font.clone();
    }
    if from.is_some_and(|f| run.east_asian_font == f.east_asian_font) {
        run.east_asian_font = to.east_asian_font.clone();
    }
}

/// What was read, moved onto the new inheritance: each original gets the
/// change the layout makes to a text that sets nothing itself, as far as
/// what it set itself allows.
struct Rebaser {
    old: Option<Arc<Levels>>,
    new: Arc<Levels>,
    paragraphs: HashMap<*const ParaSource, Arc<ParaSource>>,
    runs: HashMap<*const RunSource, Arc<RunSource>>,
}

impl Rebaser {
    fn looks(&self, level: u8) -> (Option<&LevelLook>, &LevelLook) {
        let level = usize::from(level.min(8));
        (self.old.as_ref().map(|l| &l[level]), &self.new[level])
    }

    fn run(&mut self, source: &Arc<RunSource>, level: u8) -> Arc<RunSource> {
        if let Some(done) = self.runs.get(&Arc::as_ptr(source)) {
            return done.clone();
        }
        let mut original = source.original.clone();
        let (from, to) = self.looks(level);
        follow_run(&mut original, Some(source), None, from, to);
        let made = Arc::new(RunSource {
            original,
            ..(**source).clone()
        });
        self.runs.insert(Arc::as_ptr(source), made.clone());
        made
    }

    fn paragraph(&mut self, source: &Arc<ParaSource>) -> Arc<ParaSource> {
        if let Some(done) = self.paragraphs.get(&Arc::as_ptr(source)) {
            return done.clone();
        }
        let level = source.original.level;
        let runs: Vec<Arc<RunSource>> = source.runs.iter().map(|r| self.run(r, level)).collect();
        let mut original = source.original.clone();
        let (from, to) = self.looks(level);
        follow_paragraph(&mut original, Some(source), None, from, to);
        for (i, run) in original.runs.iter_mut().enumerate() {
            match runs.get(i) {
                Some(made) => {
                    *run = Run {
                        source: None,
                        ..made.original.clone()
                    }
                }
                None => follow_run(run, None, None, from, to),
            }
        }
        follow_run(&mut original.end, None, None, from, to);
        original.end_size = original.end.size;
        let made = Arc::new(ParaSource {
            original,
            runs,
            ..(**source).clone()
        });
        self.paragraphs.insert(Arc::as_ptr(source), made.clone());
        made
    }

    fn shape(&mut self, body: &mut TextBody, source: &mut ShapeSource) {
        source.paragraphs = source
            .paragraphs
            .iter()
            .map(|p| self.paragraph(p))
            .collect();
        for paragraph in &mut body.paragraphs {
            let level = paragraph
                .source
                .as_ref()
                .map_or(paragraph.level, |s| s.original.level);
            if let Some(old) = paragraph.source.clone() {
                paragraph.source = Some(self.paragraph(&old));
            }
            for run in paragraph.runs.iter_mut().chain([&mut paragraph.end]) {
                if let Some(old) = run.source.clone() {
                    run.source = Some(self.run(&old, level));
                }
            }
        }
    }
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
