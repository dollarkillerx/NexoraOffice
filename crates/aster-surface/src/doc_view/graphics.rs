//! Shapes, groups and charts as objects, the fill and line of shapes and
//! text boxes, new shapes, and text in a shape: what the view adds to the
//! picture commands of `objects.rs`.
//!
//! **Selecting.** A press on a shape, group or chart selects it like a
//! picture (the selection is its object character): the handles resize it
//! (freely; a line only along its length), pressing on it moves it, the
//! arrow keys nudge a floating one, Delete removes it, and
//! [`DocView::set_picture_layout`] and [`DocView::set_wrap_side`] work as for
//! a picture. A group scales its children with its frame. A shape that has
//! no fill is selected by its outline only (a press inside is on the text
//! behind it), and so is any shape behind the text. Only shapes in the body,
//! headers, footers and notes can be selected; shapes inside a text box or a
//! group are drawn only.
//!
//! **Fill and line** ([`DocView::shape_fill`], [`DocView::shape_line`] and
//! their setters) act on the shape or text box that is selected as an
//! object, or on the text box the caret is in. Each is one step of undo.
//!
//! **New shapes** ([`DocView::insert_shape`]) are put at the start of the
//! selection and selected. **Text in a shape**: [`DocView::add_shape_text`]
//! (and a double click on a shape that has none) turns the selected shape
//! into one with an empty text and puts the caret in it.

use aster_layout::{Item, Rect as PageRect};
use aster_writer::edit::{self, FillState, GraphicKind, LineStyle, Selection, ShapeKind};
use aster_writer::{OBJECT, Pos, Rgba};

use super::DocView;
use super::objects::ObjectKind;

/// How far outside its frame a press still hits a shape, points; the frame
/// of a flat line has no inside.
const HIT_PAD: f32 = 3.0;

impl DocView {
    /// Where the frame of the shape, group or chart whose object character
    /// starts at `pos` is drawn: the page, the rectangle in its points and
    /// whether a press inside it is on the drawing. Looked for on the page of
    /// the anchor first.
    pub(super) fn graphic_frame(&self, pos: &Pos) -> Option<(usize, PageRect, bool)> {
        let caret_page = self
            .layout
            .caret_on(self.page_for(pos.path.story), pos)
            .map(|caret| caret.page);
        let only = pos.path.story.is_marginal().then_some(caret_page).flatten();
        let mut found: Vec<(usize, PageRect, bool)> = Vec::new();
        for (index, page) in self.layout.pages.iter().enumerate() {
            if only.is_some_and(|p| p != index) {
                continue;
            }
            for item in &page.items {
                if let Item::Object(o) = item
                    && o.source.path == pos.path
                    && o.source.offset == pos.offset
                {
                    found.push((index, o.rect, o.solid));
                }
            }
        }
        found
            .iter()
            .find(|(page, _, _)| Some(*page) == caret_page)
            .or(found.first())
            .copied()
    }

    /// The topmost shape, group or chart under a point of a page (points):
    /// its index among the page's items and the position of its object
    /// character.
    pub(super) fn graphic_hit(&self, page: usize, x: f32, y: f32) -> Option<(usize, Pos)> {
        let items = &self.layout.pages.get(page)?.items;
        items.iter().enumerate().rev().find_map(|(index, item)| {
            let Item::Object(o) = item else {
                return None;
            };
            // A graphic in a tracked deletion has the offset no object has
            // and cannot be pressed.
            if o.source.offset == usize::MAX {
                return None;
            }
            let r = o.rect;
            let outer = x >= r.x0 - HIT_PAD
                && x <= r.x1 + HIT_PAD
                && y >= r.y0 - HIT_PAD
                && y <= r.y1 + HIT_PAD;
            let inner = x > r.x0 + HIT_PAD
                && x < r.x1 - HIT_PAD
                && y > r.y0 + HIT_PAD
                && y < r.y1 - HIT_PAD;
            (outer && (o.solid || !inner))
                .then(|| (index, Pos::new(o.source.path.clone(), o.source.offset)))
        })
    }

    /// What kind of graphic is selected as an object: a shape, a line, a
    /// group or a chart. `None` where something else (or nothing) is.
    pub fn selected_graphic(&self) -> Option<GraphicKind> {
        let (_, drawing, kind) = self.selected_object_drawing()?;
        (kind == ObjectKind::Graphic)
            .then(|| edit::graphic_kind(drawing))
            .flatten()
    }

    // --- Fill and line ---

    /// The drawing whose fill and line the commands change: the shape or
    /// text box selected as an object, else the text box the caret is in.
    fn style_target(&self) -> Option<Pos> {
        if let Some((pos, drawing, _)) = self.selected_object_drawing() {
            return edit::can_style(drawing).then_some(pos);
        }
        let story = self.in_text_box()?;
        let site = self.document.text_box_site(story)?;
        let pos = Pos::new(site.host, site.offset);
        edit::drawing_at(&self.document, &pos)
            .filter(|drawing| edit::can_style(drawing))
            .map(|_| pos)
    }

    /// What the shape or text box that is selected (or the text box the caret
    /// is in) is filled with; `None` where there is none or it cannot be
    /// changed (a group, a chart, a picture).
    pub fn shape_fill(&self) -> Option<FillState> {
        let pos = self.style_target()?;
        edit::shape_fill(edit::drawing_at(&self.document, &pos)?)
    }

    /// Its outline: `Some(None)` for no line.
    pub fn shape_line(&self) -> Option<Option<LineStyle>> {
        let pos = self.style_target()?;
        edit::shape_line(edit::drawing_at(&self.document, &pos)?)
    }

    /// Fill it with a solid colour, or with nothing. One step of undo. False
    /// where [`DocView::shape_fill`] is `None`, while composing, or it has
    /// that fill already.
    pub fn set_shape_fill(&mut self, fill: Option<Rgba>) -> bool {
        if self.compose.is_some() {
            return false;
        }
        let Some(at) = self.style_target() else {
            return false;
        };
        self.apply(None, true, |document, selection| {
            edit::set_shape_fill(document, &at, fill).then(|| selection.clone())
        })
    }

    /// Give it an outline (width 0.25 to 6 points), or none. One step of
    /// undo. False where [`DocView::shape_line`] is `None`, while composing,
    /// or it has that outline already.
    pub fn set_shape_line(&mut self, line: Option<LineStyle>) -> bool {
        if self.compose.is_some() {
            return false;
        }
        let Some(at) = self.style_target() else {
            return false;
        };
        self.apply(None, true, |document, selection| {
            edit::set_shape_line(document, &at, line).then(|| selection.clone())
        })
    }

    // --- New shapes ---

    /// Whether [`DocView::insert_shape`] can be used: as for a text box.
    pub fn can_insert_shape(&self) -> bool {
        self.can_insert_text_box()
    }

    /// Put a new shape at the start of the selection and select it (see
    /// [`edit::insert_shape`] for what it is like); tracked as an insertion
    /// while tracking. One step of undo. False where
    /// [`DocView::can_insert_shape`] says no.
    pub fn insert_shape(&mut self, kind: ShapeKind) -> bool {
        if !self.can_insert_shape() {
            return false;
        }
        let who = self.recorder();
        self.apply(None, false, |document, selection| {
            let (at, _) = selection.ordered();
            let start = edit::record::insert_shape(document, who.as_ref(), &at, kind)?;
            let end = Pos::new(start.path.clone(), start.offset + OBJECT.len());
            Some(Selection::new(start, end))
        })
    }

    // --- Text in a shape ---

    /// Whether [`DocView::add_shape_text`] can be used: a shape that is not
    /// a line and has no text is selected as an object.
    pub fn can_add_shape_text(&self) -> bool {
        self.compose.is_none()
            && !self.is_dragging()
            && self
                .selected_object_drawing()
                .is_some_and(|(pos, _, kind)| {
                    kind == ObjectKind::Graphic && edit::can_add_shape_text(&self.document, &pos)
                })
    }

    /// Give the selected shape an empty text and put the caret in it. One
    /// step of undo. False where [`DocView::can_add_shape_text`] says no.
    pub fn add_shape_text(&mut self) -> bool {
        if !self.can_add_shape_text() {
            return false;
        }
        let Some((at, _, _)) = self.selected_object_drawing() else {
            return false;
        };
        self.add_text_at(at)
    }

    fn add_text_at(&mut self, at: Pos) -> bool {
        self.apply(None, false, |document, _| {
            let story = edit::add_shape_text(document, &at)?;
            Some(Selection::caret(document.story_start(story)?))
        })
    }

    /// A double click at a point of the window (physical pixels) on a shape
    /// that has no text gives it one. `None` where there is no such shape.
    pub(super) fn press_shape_text(&mut self, x: f64, y: f64) -> Option<bool> {
        let (start, _, _) = self.object_at(x, y)?;
        if !edit::can_add_shape_text(&self.document, &start) {
            return None;
        }
        Some(self.add_text_at(start))
    }
}
