//! What the window needs for a context menu and a few small questions: which
//! thumbnail or shape a right click is on (and the selection it makes), why a
//! selection cannot be made into a group, whether a shape can be entered to
//! type, and whether a pointer in the show is over a link that a click would
//! follow.

use aster_slides::Role;
use vello_cpu::kurbo::Point;

use super::{LinkTarget, Selection, SlideView};

/// What a right click was on, after the selection was made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContextHit {
    /// In the strip of thumbnails: on slide `n`, or on nothing.
    Strip(Option<usize>),
    /// On a shape of the slide (the first of the selected ones).
    Shape(usize),
    /// On the slide where there is no shape.
    Slide,
}

/// Why several selected objects cannot be made into one group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupRefusal {
    /// A placeholder (a title, a body or a footer of the layout) is among
    /// them.
    Placeholder,
    /// A shape that comes from the layout or the master is among them.
    Layout,
    /// They are not all in the same place: some are in a group and some are
    /// not, or they are in different groups.
    Apart,
    /// A shape is in a kind of group this program does not edit.
    Unsupported,
}

impl SlideView {
    /// A right click at a point (physical pixels): it selects what is under
    /// it the way a left click does, unless that is part of the selection
    /// already (a text being typed in, or a cell of a table, is moved to
    /// the point: that is what the table's own commands act on). A
    /// composition is committed first. `None` during a show.
    pub fn context_press(&mut self, x: f64, y: f64) -> Option<ContextHit> {
        if self.presenting {
            return None;
        }
        self.commit_preedit();
        if let Some(index) = self.thumb_at(x, y) {
            let kept = self.strip_focus && self.slides_selected.contains(&index);
            if !kept {
                self.press_with(x, y, false, false, 1);
                self.release();
            }
            return Some(ContextHit::Strip(Some(index)));
        }
        if x < self.strip_width() {
            return Some(ContextHit::Strip(None));
        }
        let under = self.shape_at(Point::new(x, y));
        let in_cell = matches!(
            self.selection,
            Selection::Text { cell: Some(_), .. } | Selection::Cells { .. }
        ) && under.is_some_and(|i| self.is_table(i));
        let kept = under.is_some_and(|i| self.selection.shapes().contains(&i))
            && !matches!(self.selection, Selection::Text { cell: Some(_), .. })
            && !(in_cell && !matches!(self.selection, Selection::Cells { .. }));
        if !kept {
            self.press_with(x, y, false, false, 1);
            self.release();
        }
        Some(match self.selection.shapes().first() {
            Some(&shape) if under.is_some() => ContextHit::Shape(shape),
            _ => ContextHit::Slide,
        })
    }

    /// Why [`SlideView::can_group`] says no for a selection of two or more
    /// objects; `None` when they can be grouped, when fewer than two are
    /// selected, and where a group is not asked for (text being typed, cells
    /// selected, the thumbnails in focus).
    pub fn group_refusal(&self) -> Option<GroupRefusal> {
        if self.strip_focus
            || matches!(
                self.selection,
                Selection::Text { .. } | Selection::Cells { .. }
            )
        {
            return None;
        }
        let slide = self.presentation.slides.get(self.current)?;
        let objects = self.selected_objects();
        if objects.len() < 2 || slide.can_group(&objects) {
            return None;
        }
        let mut parent = None;
        for (n, object) in objects.iter().enumerate() {
            let Some(p) = slide.parent_of(*object) else {
                return Some(GroupRefusal::Unsupported);
            };
            if n == 0 {
                parent = Some(p);
            } else if parent != Some(p) {
                return Some(GroupRefusal::Apart);
            }
            if objects[..n].contains(object) {
                return Some(GroupRefusal::Unsupported);
            }
        }
        let mut refusal = None;
        for i in slide.leaves(&objects) {
            let Some(shape) = slide.shapes.get(i) else {
                continue;
            };
            if shape.inherited {
                return Some(GroupRefusal::Layout);
            }
            if shape.placeholder.is_some()
                || matches!(shape.role, Role::Title | Role::Body | Role::Footer)
            {
                refusal = refusal.or(Some(GroupRefusal::Placeholder));
            } else if shape
                .source
                .as_ref()
                .is_some_and(|src| src.group.is_some() && src.child.is_none())
            {
                refusal = refusal.or(Some(GroupRefusal::Unsupported));
            }
        }
        refusal.or(Some(GroupRefusal::Unsupported))
    }

    /// Whether [`SlideView::begin_text`] has a shape to type in: one shape
    /// (or table) is selected and takes text, and no show runs.
    pub fn can_begin_text(&self) -> bool {
        if self.presenting || self.strip_focus {
            return false;
        }
        match self.selection {
            Selection::Shape(shape) => self
                .presentation
                .slides
                .get(self.current)
                .and_then(|slide| slide.shapes.get(shape))
                .is_some_and(|found| found.takes_text() || found.table.is_some()),
            _ => false,
        }
    }

    /// Put the caret in the selected shape's text (Enter does the same):
    /// all of it is selected for typing over. False where
    /// [`SlideView::can_begin_text`] is.
    pub fn begin_text(&mut self) -> bool {
        self.commit_preedit();
        if !self.can_begin_text() || !self.begin_typing() {
            return false;
        }
        self.touch();
        true
    }

    /// In the show: whether a click at a point would follow a link (the
    /// pointer then takes the pointing hand). False where the click would go
    /// on to the next step, where the link is one the program does not
    /// follow, and outside a show.
    pub fn show_link_hover(&mut self, x: f64, y: f64) -> bool {
        if !self.presenting || !self.show_is_plain() {
            return false;
        }
        !matches!(
            self.link_at(x, y),
            None | Some(LinkTarget::MissingSlide | LinkTarget::Other(_))
        )
    }
}
