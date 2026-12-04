//! Copying, cutting and pasting shapes and slides.
//!
//! The view returns a value ([`ShapeClip`], [`SlideClip`]) and the window
//! keeps it on its own clipboard, as Writer does for its fragments; the text
//! copy and paste of a caret in text stay what they were
//! ([`SlideView::copy`], [`SlideView::paste`]).
//!
//! A paste on the slide the shapes came from, in the presentation they came
//! from, writes copies of the shapes' own elements (as `duplicate_shape`
//! does); anywhere else the shapes become new shapes, and what the saver
//! cannot write as new ([`aster_slides::clip::can_write_as_new`]) is left
//! out and counted. Slides are copied and pasted in `deck.rs`: within their
//! presentation as copies of their parts, into another as new slides.

use std::sync::atomic::{AtomicU64, Ordering};

use aster_slides::Frame;
use aster_slides::clip::{PasteOutcome, ShapeClip, as_new_shape, can_write_as_new, slide_key};

use super::Selection;
use crate::slide_view::SlideView;

/// How far each further paste on the slide of origin moves the shapes: a
/// quarter inch, EMU.
const SHIFT: i64 = 228_600;
/// The most steps of shift: after that pastes land on each other again.
const MOST_SHIFTS: u32 = 10;

static NEXT_VIEW: AtomicU64 = AtomicU64::new(1);

/// Which view this is, and how far its last clip was pasted.
#[derive(Debug)]
pub(crate) struct Pasting {
    id: u64,
    /// The clip last pasted or copied and how many shifts were used.
    used: Option<(u64, u32)>,
}

impl Default for Pasting {
    fn default() -> Self {
        Self {
            id: NEXT_VIEW.fetch_add(1, Ordering::Relaxed),
            used: None,
        }
    }
}

impl SlideView {
    /// Which presentation this view shows, for clips: a clip made here and
    /// pasted here is a paste within the presentation.
    pub fn clip_id(&self) -> u64 {
        self.pasting.id
    }

    /// Whether [`SlideView::copy_shapes`] has shapes to take: shapes
    /// selected, or a caret (no range) in a shape's text.
    pub fn can_copy_shapes(&self) -> bool {
        if self.strip_focus || self.copyable().is_empty() {
            return false;
        }
        match &self.selection {
            Selection::Text { anchor, caret, .. } => anchor == caret,
            _ => true,
        }
    }

    /// Whether [`SlideView::paste_shapes`] could put something on the
    /// slide.
    pub fn can_paste_shapes(&self, clip: &ShapeClip) -> bool {
        self.count() > 0 && !self.strip_focus && !clip.shapes.is_empty()
    }

    fn copyable(&self) -> Vec<usize> {
        let Some(slide) = self.presentation.slides.get(self.current) else {
            return Vec::new();
        };
        self.selection
            .shapes()
            .into_iter()
            .filter(|&i| slide.shapes.get(i).is_some_and(|s| !s.inherited))
            .collect()
    }

    /// The selected shapes as a clip for the window's clipboard; with `cut`
    /// they are taken off the slide (one step of the history). `None` when
    /// no shape is selected, or text is selected inside one (copy that with
    /// [`SlideView::copy`]).
    pub fn copy_shapes(&mut self, cut: bool) -> Option<ShapeClip> {
        self.commit_preedit();
        if !self.can_copy_shapes() {
            return None;
        }
        let slide = self.presentation.slides.get(self.current)?;
        let (shapes, groups) = super::groups::clip_parts(slide, &self.copyable());
        let mut clip = ShapeClip::new(
            shapes,
            self.pasting.id,
            slide_key(slide, self.current),
            self.presentation.size,
        );
        clip.groups = groups;
        // A copy leaves the original where it is, so the first paste moves;
        // a cut pastes in the same place first.
        self.pasting.used = Some((clip.id, u32::from(!cut)));
        if cut {
            self.delete_shape();
        }
        Some(clip)
    }

    /// Put the clip's shapes on the current slide and select them. They move
    /// a little further down and to the right with each paste on the slide
    /// they came from, and stay where they were on any other.
    pub fn paste_shapes(&mut self, clip: &ShapeClip) -> PasteOutcome {
        self.commit_preedit();
        if !self.can_paste_shapes(clip) {
            return PasteOutcome::default();
        }
        let index = self.current;
        let slide = &self.presentation.slides[index];
        let own_slide =
            clip.from_view == self.pasting.id && clip.from_slide == slide_key(slide, index);
        let shift = if own_slide {
            let used = match self.pasting.used {
                Some((id, used)) if id == clip.id => used,
                _ => 1,
            };
            self.pasting.used = Some((clip.id, used + 1));
            i64::from(used.min(MOST_SHIFTS)) * SHIFT
        } else {
            0
        };
        let (width, height) = self.presentation.size;
        let ids: std::collections::HashSet<u64> =
            self.presentation.slides.iter().map(|s| s.id).collect();
        let resized = clip.size != self.presentation.size;
        if !clip.groups.is_empty() {
            return self.paste_grouped(clip, own_slide, shift, resized);
        }
        let mut shapes = Vec::new();
        let mut origins: Vec<(u32, u32)> = Vec::new();
        let mut left_out = 0;
        for shape in &clip.shapes {
            let origin = (
                shape.anim_id,
                shape
                    .source
                    .as_ref()
                    .filter(|s| !s.copy)
                    .map_or(0, |s| s.id),
            );
            let mut shape = if own_slide && shape.source.is_some() {
                let mut copy = shape.clone();
                if let Some(source) = copy.source.as_mut() {
                    source.copy = true;
                }
                copy
            } else if can_write_as_new(shape) {
                as_new_shape(shape)
            } else {
                left_out += 1;
                continue;
            };
            // A link to a slide of another presentation points at nothing
            // here; one to a slide of this presentation that is gone too.
            if clip.from_view != self.pasting.id {
                aster_slides::link::drop_slide_links_in_shape(&mut shape);
            } else {
                aster_slides::link::drop_dead_slide_links_in_shape(&mut shape, &ids);
            }
            shape.anim_id = 0;
            origins.push(origin);
            shape.frame.x += shift;
            shape.frame.y += shift;
            if resized || shift > 0 {
                // Keep what moved or came from a larger slide on this one.
                shape.frame.x = shape.frame.x.min(width - shape.frame.width).max(0);
                shape.frame.y = shape.frame.y.min(height - shape.frame.height).max(0);
            }
            shapes.push(shape);
        }
        let pasted = shapes.len();
        if pasted == 0 {
            return PasteOutcome { pasted, left_out };
        }
        if !own_slide {
            // On another slide the copies step aside from a shape that has
            // its corner where theirs is, all together.
            let frames: Vec<Frame> = shapes.iter().map(|s| s.frame).collect();
            let (dx, dy) = aster_slides::place::step_aside(slide, &frames, (width, height));
            for shape in &mut shapes {
                shape.frame.x += dx;
                shape.frame.y += dy;
            }
        }
        let changed = self.edit(None, |slide, selection, _| {
            let first = slide.shapes.len();
            slide.shapes.extend(shapes);
            slide.renumber_copies(first);
            if own_slide {
                // The pasted shapes play with the shapes they were copied
                // from, when those are still on the slide.
                for (n, (anim, file)) in origins.into_iter().enumerate() {
                    let original = slide.shapes[..first].iter().position(|s| {
                        (anim != 0 && s.anim_id == anim)
                            || (file != 0
                                && s.source.as_ref().is_some_and(|x| !x.copy && x.id == file))
                    });
                    if let Some(original) = original {
                        slide.copy_effects(original, first + n, aster_ooxml::animate::retarget);
                    }
                }
            }
            *selection = Selection::of((first..slide.shapes.len()).collect());
            true
        });
        if !changed {
            return PasteOutcome::default();
        }
        PasteOutcome { pasted, left_out }
    }
}
