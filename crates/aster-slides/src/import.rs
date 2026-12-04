//! A slide copied from another presentation, made into a new slide of this
//! one.
//!
//! The slide takes the layout of the same name in the target, else one of
//! the same `type`, else one with the same placeholders, else the first.
//! Its placeholders that find their counterpart on that layout (as
//! [`crate::layout::match_placeholders`] pairs them) become the layout's
//! placeholders with the slide's text in them, written with the looks the
//! text had; everything else the saver can write as new (text boxes,
//! shapes, lines, pictures with their bytes, tables) becomes a new shape,
//! and what it cannot (charts, diagrams, other graphics) is left out and
//! counted. The notes, the hidden flag, the slide's own background and the
//! "hide background graphics" flag come along; so do the date, footer and
//! slide number, where the target layout has them. The slide's own
//! transition comes along (unless it is a kind that cannot be written); its
//! animations do not, because they name the shapes of the source slide and
//! the new slide's shapes are new ones; the master and the layouts of the source
//! stay behind ("keep source formatting" is not done).
//!
//! Frames of what is not a placeholder are scaled to fit when the pages
//! differ in size, as [`crate::deck::SizeScale::Fit`] does.

use crate::clip::{ClipLayout, as_new_shape, can_write_as_new, layout_signature, plain_body};
use crate::deck::{SizeMap, SizeScale, set_hide_background_graphics};
use crate::fields::Date;
use crate::footers::{self, FooterOptions};
use crate::layout::match_placeholders;
use crate::{Placeholder, Presentation, Shape, Slide};

/// A slide made for another presentation.
#[derive(Clone, Debug)]
pub struct Imported {
    pub slide: Slide,
    /// Shapes that could not be written there and were left out.
    pub left_out: usize,
}

/// The layout of `target` a slide from `from` goes on.
pub fn pick_layout(target: &Presentation, from: Option<&ClipLayout>) -> Option<usize> {
    if target.layouts.is_empty() {
        return None;
    }
    let by = |test: &dyn Fn(&crate::Layout) -> bool| target.layouts.iter().position(test);
    let found = from.and_then(|from| {
        by(&|l| l.name == from.name)
            .or_else(|| {
                from.kind
                    .as_deref()
                    .and_then(|kind| by(&|l| l.kind.as_deref() == Some(kind)))
            })
            .or_else(|| by(&|l| layout_signature(l) == from.signature))
    });
    Some(found.unwrap_or(0))
}

/// Make `slide` (from a presentation of page size `from_size` whose layout
/// for it was `from`) into a new slide of `target`. `number` is the number
/// it will have, `seed` makes ids of new fields.
pub fn import_slide(
    slide: &Slide,
    from: Option<&ClipLayout>,
    from_size: (i64, i64),
    target: &Presentation,
    number: u32,
    today: Date,
    seed: &mut u64,
) -> Option<Imported> {
    let index = pick_layout(target, from)?;
    let layout = &target.layouts[index];
    let mut base = layout.slide.clone();
    base.layout = Some(index);
    base.source = None;
    base.hidden = slide.hidden;
    base.notes = slide.notes.clone();
    // The transition goes along (when it can be written). The animations do
    // not: they name the shapes of the source slide by id, and the shapes of
    // the new slide are new ones with new ids, so an effect could name a
    // shape that is not the one it was made for.
    base.transition = slide
        .transition
        .clone()
        .filter(|transition| transition.kind.writable());
    if slide.background_own {
        base.background_own = true;
        base.background = slide.background.clone();
    }
    if slide.hide_background_graphics {
        set_hide_background_graphics(&mut base, Some(layout), true);
    }
    let map = (from_size != target.size && from_size.0 > 0 && from_size.1 > 0)
        .then(|| SizeMap::between(from_size, target.size, SizeScale::Fit));

    // The placeholders of the slide that are not date, footer or number.
    let own: Vec<&Shape> = slide
        .shapes
        .iter()
        .filter(|s| !s.inherited && !footers::is_footer(s))
        .collect();
    let target_slots: Vec<usize> = base
        .shapes
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.inherited && s.placeholder.is_some())
        .map(|(i, _)| i)
        .collect();
    let target_kinds: Vec<Placeholder> = target_slots
        .iter()
        .filter_map(|&i| base.shapes[i].placeholder.clone())
        .collect();
    // Placeholders that only hold text are matched; the ones that hold a
    // picture, a table or a chart go as shapes of their own.
    let text_placeholders: Vec<&Shape> = own
        .iter()
        .copied()
        .filter(|s| {
            s.placeholder.is_some()
                && s.text.is_some()
                && s.picture.is_none()
                && s.table.is_none()
                && s.chart.is_none()
        })
        .collect();
    let kinds: Vec<Placeholder> = text_placeholders
        .iter()
        .filter_map(|s| s.placeholder.clone())
        .collect();
    let matched = match_placeholders(&kinds, &target_kinds);
    let mut filled: Vec<*const Shape> = Vec::new();
    for (shape, found) in text_placeholders.iter().zip(&matched) {
        let Some(found) = *found else { continue };
        let slot = &mut base.shapes[target_slots[found]];
        let (Some(text), Some(own_body)) = (slot.text.as_mut(), shape.text.as_ref()) else {
            continue;
        };
        let plain = plain_body(own_body);
        text.paragraphs = plain.paragraphs;
        if text.paragraphs.is_empty() {
            text.paragraphs.push(Default::default());
        }
        filled.push(*shape as *const Shape);
    }
    let mut left_out = 0;
    for shape in own {
        if filled.contains(&(shape as *const Shape)) {
            continue;
        }
        if !can_write_as_new(shape) {
            left_out += 1;
            continue;
        }
        let mut new = as_new_shape(shape);
        if let Some(map) = &map {
            new.frame = map.frame(new.frame);
        }
        base.shapes.push(new);
    }
    // The date, footer and slide number the slide had, where the layout has
    // them.
    let options = footers::options_of(slide, true);
    if options != FooterOptions::default() {
        footers::apply(&mut base, Some(layout), &options, number, today, seed);
    }
    Some(Imported {
        slide: base,
        left_out,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Frame, Geometry, Layout, Paragraph, Role, Run, TextBody};
    use std::sync::Arc;

    fn ph(kind: &str, idx: u32, text: &str, frame: Frame) -> Shape {
        let mut shape = Shape::new(frame, Geometry::Rect, Role::Body);
        shape.placeholder = Some(Placeholder {
            kind: kind.to_owned(),
            idx: Some(idx),
        });
        shape.text = Some(TextBody {
            paragraphs: vec![Paragraph {
                runs: vec![Run::new(text, 20.0)],
                ..Paragraph::default()
            }],
            ..TextBody::default()
        });
        shape
    }

    fn target() -> Presentation {
        let layout = |name: &str, kind: &str, shapes: Vec<Shape>| Layout {
            name: name.to_owned(),
            part: format!("ppt/slideLayouts/{name}.xml"),
            slide: Slide {
                shapes,
                ..Slide::default()
            },
            kind: Some(kind.to_owned()),
            footers: Vec::new(),
            hf: Default::default(),
        };
        Presentation {
            layouts: vec![
                layout(
                    "Title",
                    "title",
                    vec![ph("ctrTitle", 0, "", Frame::new(1, 1, 100, 100))],
                ),
                layout(
                    "Content",
                    "obj",
                    vec![
                        ph("title", 0, "", Frame::new(5, 5, 50, 50)),
                        ph("body", 1, "", Frame::new(7, 70, 500, 500)),
                    ],
                ),
            ],
            ..Presentation::default()
        }
    }

    #[test]
    fn a_slide_takes_the_layout_of_the_same_name_or_type_and_fills_its_placeholders() {
        let target = target();
        let from = ClipLayout {
            name: "Titel und Inhalt".into(),
            kind: Some("obj".into()),
            signature: String::new(),
        };
        assert_eq!(pick_layout(&target, Some(&from)), Some(1));
        let unknown = ClipLayout {
            name: "x".into(),
            kind: None,
            signature: "none".into(),
        };
        assert_eq!(pick_layout(&target, Some(&unknown)), Some(0));
        let mut slide = Slide::default();
        slide
            .shapes
            .push(ph("title", 0, "Hello", Frame::new(9, 9, 9, 9)));
        slide
            .shapes
            .push(ph("body", 1, "World", Frame::new(9, 9, 9, 9)));
        let mut chart = Shape::new(Frame::new(1, 1, 5, 5), Geometry::Rect, Role::Chart);
        chart.chart = None;
        slide.shapes.push(chart);
        slide.shapes.push(Shape::new(
            Frame::new(10, 10, 20, 20),
            Geometry::Rect,
            Role::Shape,
        ));
        slide.notes = Some("note".into());
        slide.hidden = true;
        slide.background_own = true;
        slide.background = Some(crate::Fill::Solid([1, 2, 3, 255]));
        let mut seed = 1;
        let today = Date {
            year: 2026,
            month: 1,
            day: 1,
        };
        let out = import_slide(
            &slide,
            Some(&from),
            (100, 100),
            &target,
            1,
            today,
            &mut seed,
        )
        .expect("a layout");
        assert_eq!(out.left_out, 1);
        let new = out.slide;
        assert_eq!(new.layout, Some(1));
        assert_eq!(new.shapes.len(), 3);
        // The placeholders keep the target's places and take the text.
        assert_eq!(new.shapes[0].frame, Frame::new(5, 5, 50, 50));
        assert_eq!(new.shapes[0].text.as_ref().unwrap().plain_text(), "Hello");
        assert_eq!(new.shapes[1].text.as_ref().unwrap().plain_text(), "World");
        assert!(new.shapes[2].placeholder.is_none() && new.shapes[2].source.is_none());
        assert!(new.hidden && new.background_own);
        assert_eq!(new.notes.as_deref(), Some("note"));
        let _ = Arc::new(0);
    }
}
