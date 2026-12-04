//! Commands of the editor for what a slide does in a show: its transition,
//! and taking its animations away. Each is one step of the history.

use aster_slides::{AnimationCount, Scope, Transition};

use super::SlideView;
use super::editing::Selection;

/// Which animations `remove_animations` takes away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnimationScope {
    /// All of the current slide's.
    Slide,
    /// Those of the selected shapes.
    SelectedShapes,
    /// All of the slides selected in the strip.
    SelectedSlides,
    /// All of every slide's.
    AllSlides,
}

impl SlideView {
    /// The transition into the current slide.
    pub fn transition(&self) -> Option<&Transition> {
        self.presentation
            .slides
            .get(self.current)
            .and_then(|s| s.transition.as_ref())
    }

    /// The slides a scope names; `Selected` is the strip's selection (the
    /// current slide is always one of them).
    fn scope_slides(&self, scope: Scope) -> Vec<usize> {
        self.presentation
            .scope_slides(scope, self.current, &self.selected_slides())
    }

    /// Whether `transition` can be given to the slides of `scope`: there
    /// are such slides, and the kind is one this program can write (`None`,
    /// taking the transition away, always can).
    pub fn can_set_transition(&self, transition: &Option<Transition>, scope: Scope) -> bool {
        !self.scope_slides(scope).is_empty()
            && transition.as_ref().is_none_or(|t| t.kind.writable())
    }

    /// Give the slides of `scope` this transition, or none. Only the
    /// transition element of each slide is written when saving. One step of
    /// the history. `false` when nothing changed: no such slides, the kind
    /// cannot be written (morph, unknown kinds), or they had it already.
    pub fn set_transition(&mut self, transition: Option<Transition>, scope: Scope) -> bool {
        self.commit_preedit();
        if !self.can_set_transition(&transition, scope) {
            return false;
        }
        let targets = self.scope_slides(scope);
        if targets
            .iter()
            .all(|&i| self.presentation.slides[i].transition == transition)
        {
            return false;
        }
        if let [only] = targets[..]
            && only == self.current
        {
            return self.edit(None, move |slide, _, _| {
                slide.transition = transition;
                true
            });
        }
        self.edit_deck(move |slides, _| {
            for &i in &targets {
                if let Some(slide) = slides.get_mut(i) {
                    slide.transition = transition.clone();
                }
            }
            true
        })
    }

    /// How many animation steps and effects of each class the current
    /// slide has that can play.
    pub fn animation_count(&self) -> AnimationCount {
        self.presentation
            .slides
            .get(self.current)
            .map(|s| s.animation_count())
            .unwrap_or_default()
    }

    /// Whether the scope has animations to take away: for the slide, it
    /// has some that play; for the selected shapes, one of them has.
    pub fn has_animations(&self, scope: AnimationScope) -> bool {
        let Some(slide) = self.presentation.slides.get(self.current) else {
            return false;
        };
        match scope {
            AnimationScope::Slide => slide.has_animations(),
            AnimationScope::SelectedShapes => {
                self.selection
                    .shapes()
                    .iter()
                    .any(|&shape| slide.shape_has_animation(shape))
                    || self.selected_group_ids().into_iter().any(|g| {
                        slide.group_has_animation(g)
                            || slide
                                .inner_groups(g)
                                .into_iter()
                                .any(|i| slide.group_has_animation(i))
                    })
            }
            AnimationScope::SelectedSlides => self.any_animations(Scope::Selected),
            AnimationScope::AllSlides => self.any_animations(Scope::All),
        }
    }

    fn any_animations(&self, scope: Scope) -> bool {
        self.scope_slides(scope)
            .iter()
            .any(|&i| self.presentation.slides[i].has_animations())
    }

    /// Whether shape `shape` of the current slide has an animation, for the
    /// marker the window draws.
    pub fn shape_has_animation(&self, shape: usize) -> bool {
        self.presentation
            .slides
            .get(self.current)
            .is_some_and(|slide| slide.shape_has_animation(shape))
    }

    /// The groups of the selection (empty unless groups are selected).
    fn selected_group_ids(&self) -> Vec<u32> {
        match &self.selection {
            Selection::Objects { groups, .. } => groups.clone(),
            _ => Vec::new(),
        }
    }

    /// Take away the animations of the scope. One step of the history.
    /// `false` when there were none. Saving then removes the effects from
    /// the file's `p:timing` (all of it for the whole slide).
    pub fn remove_animations(&mut self, scope: AnimationScope) -> bool {
        self.commit_preedit();
        if !self.has_animations(scope) {
            return false;
        }
        let slides = match scope {
            AnimationScope::SelectedSlides => Some(self.scope_slides(Scope::Selected)),
            AnimationScope::AllSlides => Some(self.scope_slides(Scope::All)),
            _ => None,
        };
        if let Some(slides) = slides {
            return self.edit_deck(move |deck, _| {
                let mut any = false;
                for &i in &slides {
                    if let Some(slide) = deck.get_mut(i) {
                        any |= slide.remove_animations(None);
                    }
                }
                any
            });
        }
        let shapes = self.selection.shapes();
        let groups = self.selected_group_ids();
        self.edit(
            None,
            move |slide, _selection: &mut Selection, _| match scope {
                AnimationScope::Slide => slide.remove_animations(None),
                _ => slide.remove_animations_of(Some(&shapes), &groups),
            },
        )
    }
}
