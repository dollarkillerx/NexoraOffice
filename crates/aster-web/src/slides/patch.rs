//! The patch every applied change carries: exactly what changed.

use super::view::{shape_view_by_id, slide_view};
use super::wire::{ShapesPatch, SlidesPatch};
use super::work::{Delta, Work, own_ids};

/// What a client must do to its copy to follow `delta`, which led to `new`.
pub fn make(delta: &Delta, new: &Work) -> SlidesPatch {
    let mut patch = SlidesPatch::default();
    if let Some((_, order)) = &delta.order {
        patch.order = Some(order.clone());
    }
    let layouts = new.head.layouts.len();
    let mut whole = Vec::new();
    let mut shapes = Vec::new();
    // In the order of the slides, so that the patch is the same wherever
    // it is made.
    for slide in new.slides.iter() {
        let Some(d) = delta.slides.iter().find(|d| u64::from(d.id) == slide.id) else {
            continue;
        };
        let added = matches!(d.whole, Some((None, Some(_))));
        if added || d.base.is_some() {
            whole.push(slide_view(layouts, slide));
            continue;
        }
        if d.shapes.is_empty() && d.shape_order.is_none() {
            continue;
        }
        let order = own_ids(slide);
        let set = order
            .iter()
            .filter(|id| {
                d.shapes
                    .iter()
                    .any(|s| s.id == **id && s.after.is_some())
            })
            .filter_map(|id| shape_view_by_id(slide, *id))
            .collect();
        shapes.push(ShapesPatch {
            slide: d.id,
            set,
            order: d.shape_order.as_ref().map(|_| order),
        });
    }
    if !whole.is_empty() {
        patch.slides = Some(whole);
    }
    if !shapes.is_empty() {
        patch.shapes = Some(shapes);
    }
    patch
}
