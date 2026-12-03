//! Text boxes as objects, new text boxes, which side the text goes on, and
//! the crop of a picture: what the view adds to the picture commands of
//! `objects.rs`.
//!
//! **Selecting a box.** A click in the border zone of a box's frame (a few
//! pixels either side of its edge, whether the box has a visible line or not)
//! selects it instead of entering its text: the selection is its object
//! character in the story it is anchored in, as for a picture
//! ([`DocView::selected_text_box`]). With the caret in the box,
//! [`DocView::select_text_box`] (what Esc does there) selects it; a second
//! Esc, or a click elsewhere, collapses the selection into the body (or the
//! header or footer) as for any object. A selected box shows the picture's
//! handles; its border moves it, a corner resizes it (freely; Shift keeps
//! the proportions: [`DocView::drag_with_shift`]); the arrow keys nudge a
//! floating one; Backspace and Delete remove it; Enter or typing enters its
//! text at the end ([`DocView::enter_selected_text_box`]). Each change is one
//! step of undo. Only boxes of the body and of headers and footers can be
//! selected; one inside another box (it has no address) and one read from
//! VML cannot.
//!
//! **A new box** ([`DocView::insert_text_box`]) is put in the body at the
//! start of the selection and the caret goes into it.
//!
//! **Boxes that fit their text.** The layout makes such a box as tall as its
//! text needs. After an edit that changed a box's text, the height the layout
//! measured is written into the drawing (it is part of that step of undo), so
//! that the file gets the extent the box has on screen. A file that is only
//! opened and saved is not touched.
//!
//! **Which side.** [`DocView::wrap_side`] and [`DocView::set_wrap_side`] for
//! the picture or box that is selected, when its wrap is square or tight.
//!
//! **Crop.** [`DocView::picture_crop`] and [`DocView::set_picture_crop`] for
//! the picture that is selected; the shown size follows the crop.

use aster_layout::Rect as PageRect;
use aster_writer::edit::{self, Selection};
use aster_writer::{Document, OBJECT, Pos, StoryId, WrapText};

use super::DocView;
use super::objects::{EMU_PT, ObjectKind};
use super::text::sanitized;

/// How far either side of a text box's edge a press selects the box,
/// logical pixels.
const BORDER_ZONE: f64 = 4.0;

impl DocView {
    // --- Selecting ---

    /// Where the frame of the text box whose object character starts at
    /// `pos` is drawn: the page and the rectangle in its points. Looked for
    /// on the page of the anchor first.
    pub(super) fn text_box_rect(&self, pos: &Pos) -> Option<(usize, PageRect)> {
        let id = edit::text_box_story_at(&self.document, pos)?;
        let first = self
            .layout
            .caret_on(self.page_for(pos.path.story), pos)
            .map(|caret| caret.page);
        let marginal = pos.path.story.is_marginal();
        let find = |page: usize| {
            self.layout
                .text_boxes(page)
                .into_iter()
                .find(|(story, _)| *story == id)
                .map(|(_, rect)| (page, rect))
        };
        if let Some(found) = first.and_then(find) {
            return Some(found);
        }
        if marginal {
            return self.page_for(pos.path.story).and_then(find);
        }
        (0..self.layout.pages.len()).find_map(find)
    }

    /// Whether a point of the window (physical pixels) is in the border zone
    /// of `rect`, a frame on `page`: within [`BORDER_ZONE`] of its edge,
    /// either side.
    pub(super) fn on_border(&self, page: usize, rect: &PageRect, x: f64, y: f64) -> bool {
        let sheet = self.page_rect(page);
        let ppp = self.pixels_per_point();
        let zone = BORDER_ZONE * self.s();
        let (l, t) = (
            sheet.x0 + f64::from(rect.x0) * ppp,
            sheet.y0 + f64::from(rect.y0) * ppp,
        );
        let (r, b) = (
            sheet.x0 + f64::from(rect.x1) * ppp,
            sheet.y0 + f64::from(rect.y1) * ppp,
        );
        let outer = x >= l - zone && x <= r + zone && y >= t - zone && y <= b + zone;
        let inner = x > l + zone && x < r - zone && y > t + zone && y < b - zone;
        outer && !inner
    }

    /// The story of the text box that is selected as an object.
    pub fn selected_text_box(&self) -> Option<StoryId> {
        let (pos, _, kind) = self.selected_object_drawing()?;
        if kind != ObjectKind::TextBox {
            return None;
        }
        edit::text_box_story_at(&self.document, &pos)
    }

    /// Select the text box under a press at a point of the window (physical
    /// pixels) if the point is in the border zone of its frame; the box
    /// can then be moved by dragging. `Some(true)` when one was selected,
    /// `None` when the point is on no box's border.
    pub(super) fn press_text_box_border(&mut self, x: f64, y: f64) -> Option<bool> {
        if !self.is_over_page(x, y) {
            return None;
        }
        let page = self.locate(x, y).0;
        let inside = self.in_marginal();
        let (story, _) = self
            .layout
            .text_boxes(page)
            .into_iter()
            .rev()
            .filter(|(story, _)| story.is_marginal() == inside)
            .find(|(_, rect)| self.on_border(page, rect, x, y))?;
        let site = self.document.text_box_site(story)?;
        let start = Pos::new(site.host.clone(), site.offset);
        if !edit::can_select_text_box(&self.document, &start) {
            return None;
        }
        let end = Pos::new(site.host, site.offset + OBJECT.len());
        let (Some(start), Some(end)) = (
            sanitized(&self.document, start),
            sanitized(&self.document, end),
        ) else {
            return None;
        };
        self.goal_x = None;
        self.press = None;
        self.set_sel_on(start, end, Some(page));
        if let Some(info) = self.selected_object() {
            self.arm_move(&info, x, y);
        }
        Some(true)
    }

    /// With the caret in a text box, select the box as an object (what Esc
    /// does there): the selection is its object character in the story it
    /// is anchored in. False where the caret is not in a box that can be
    /// selected, or while composing.
    pub fn select_text_box(&mut self) -> bool {
        if self.compose.is_some() || self.is_dragging() {
            return false;
        }
        let Some(story) = self.in_text_box() else {
            return false;
        };
        let Some(site) = self.document.text_box_site(story) else {
            return false;
        };
        let start = Pos::new(site.host.clone(), site.offset);
        if !edit::can_select_text_box(&self.document, &start) {
            return false;
        }
        let end = Pos::new(site.host, site.offset + OBJECT.len());
        let (Some(start), Some(end)) = (
            sanitized(&self.document, start),
            sanitized(&self.document, end),
        ) else {
            return false;
        };
        self.goal_x = None;
        self.pending = None;
        let page = self.page;
        self.set_sel_on(start, end, page);
        self.touch();
        self.reveal_caret();
        true
    }

    /// With a text box selected as an object, put the caret at the end of
    /// its text. What Enter does, and typing before it types. False where no
    /// box is selected, or while composing.
    pub fn enter_selected_text_box(&mut self) -> bool {
        if self.compose.is_some() || self.is_dragging() {
            return false;
        }
        let Some(story) = self.selected_text_box() else {
            return false;
        };
        let Some(end) = self.document.story_end(story) else {
            return false;
        };
        self.goal_x = None;
        self.pending = None;
        let page = self.page;
        self.set_sel_on(end.clone(), end, page);
        self.touch();
        self.reveal_caret();
        true
    }

    // --- A new box ---

    /// Whether [`DocView::insert_text_box`] can be used: the caret is in
    /// the body, outside tables and text boxes, and nothing is composing or
    /// being dragged.
    pub fn can_insert_text_box(&self) -> bool {
        self.compose.is_none()
            && !self.is_dragging()
            && self.new_marginal.is_none()
            && self.sel.as_ref().is_some_and(|sel| {
                let at = sel.anchor.clone().min(sel.focus.clone());
                edit::can_insert_text_box(&self.document, &at)
            })
    }

    /// Put a new text box at the start of the selection, in its paragraph,
    /// and the caret into it (see [`edit::insert_text_box`] for what it is
    /// like). One step of undo. False where [`DocView::can_insert_text_box`]
    /// says no.
    pub fn insert_text_box(&mut self) -> bool {
        if !self.can_insert_text_box() {
            return false;
        }
        let who = self.recorder();
        self.apply(None, false, |document, selection| {
            let (at, _) = selection.ordered();
            let story = edit::record::insert_text_box(document, who.as_ref(), &at)?;
            Some(Selection::caret(document.story_start(story)?))
        })
    }

    // --- Which side ---

    /// The side of the text a floating picture or text box that is selected
    /// has the text on; `None` where none is selected, it is not floating
    /// with a square or tight wrap, or it cannot be changed.
    pub fn wrap_side(&self) -> Option<WrapText> {
        let (_, drawing, _) = self.selected_object_drawing()?;
        if !edit::drawing_editable(drawing) {
            return None;
        }
        edit::wrap_side(drawing)
    }

    /// Choose the side of the text for the selected picture or text box
    /// ([`edit::set_wrap_side`]). One step of undo. False where
    /// [`DocView::wrap_side`] is `None`, or it is that side already.
    pub fn set_wrap_side(&mut self, side: WrapText) -> bool {
        if self.compose.is_some() || self.wrap_side().is_none() {
            return false;
        }
        self.apply(None, true, |document, selection| {
            let (at, _) = selection.ordered();
            edit::set_wrap_side(document, &at, side).then(|| selection.clone())
        })
    }

    // --- Crop ---

    /// What is cropped off the picture that is selected: the shares of its
    /// source cut off the left, top, right and bottom (0 to 1). `None` where
    /// no picture is selected, or it was read from VML.
    pub fn picture_crop(&self) -> Option<[f32; 4]> {
        let (_, drawing, kind) = self.selected_object_drawing()?;
        if kind != ObjectKind::Picture || !edit::drawing_editable(drawing) {
            return None;
        }
        edit::picture_crop(drawing).map(|crop| crop.map(|side| side as f32))
    }

    /// Crop the selected picture ([`edit::set_picture_crop`]: each side 0
    /// to 0.95, both sides of a direction together less than 0.95); the
    /// shown size follows so that what is left keeps its scale. One step of
    /// undo. False where [`DocView::picture_crop`] is `None`, the crop is
    /// not valid, or it is the picture's already.
    pub fn set_picture_crop(&mut self, crop: [f32; 4]) -> bool {
        if self.compose.is_some() || self.picture_crop().is_none() {
            return false;
        }
        let crop = crop.map(f64::from);
        self.apply(None, true, |document, selection| {
            let (at, _) = selection.ordered();
            edit::set_picture_crop(document, &at, crop).then(|| selection.clone())
        })
    }

    // --- Boxes that fit their text ---

    /// After an edit (`before` is the document without it): the boxes that
    /// fit their text and whose text the edit changed get, as their height,
    /// the one the layout drew them with. Boxes the edit did not touch keep
    /// the extent the file gave them.
    pub(super) fn sync_fitted_heights(&mut self, before: &Document) {
        if self.layout.fitted.is_empty() {
            return;
        }
        let now = self.document.text_box_sites();
        let same_ids = before.text_box_sites().len() == now.len();
        let in_story = self.sel.as_ref().map(|sel| sel.focus.path.story);
        let mut changes = Vec::new();
        for (story, points) in self.layout.fitted.clone() {
            let Some(site) = self.document.text_box_site(story) else {
                continue;
            };
            let at = Pos::new(site.host.clone(), site.offset);
            let Some(drawing) = edit::drawing_at(&self.document, &at) else {
                continue;
            };
            let height = (f64::from(points) * EMU_PT).round() as i64;
            if drawing.size.1 == height {
                continue;
            }
            // Which boxes did the edit change? Where the numbering of boxes
            // is the same, those whose text differs; otherwise (a box was
            // added or taken away) only the one the caret is in.
            let changed = if same_ids {
                match (before.text_box(story), self.document.text_box(story)) {
                    (Some(was), Some(is)) => was.blocks != is.blocks,
                    _ => true,
                }
            } else {
                in_story == Some(story)
            };
            if changed {
                changes.push((at, height));
            }
        }
        for (at, height) in changes {
            edit::set_fitted_height(&mut self.document, &at, height);
        }
    }
}
