//! Edits for the assistant's tools: changes to any slide of the deck by
//! shape index, not by what the user has selected, each one step of undo.
//!
//! The editing commands of the window act on the current slide and its
//! selection. A tool names a slide and a shape, so these functions take
//! the slide, make the change on a copy of it in a closure and put it in as
//! one step, the way [`SlideView::edit`] does for the window. Every one
//! refuses while an input method composes and while a slide show runs
//! ([`SlideView::can_assist`]); the caller reports why.
//!
//! The user's place is kept: editing another slide does not make it the
//! current one (undo and redo do go to the slide they changed, as for any
//! step). The selection is the changed shape afterwards when the slide is the
//! current one, and nothing otherwise, so that it never points into a slide
//! whose shapes moved.

use aster_slides::table::{MAX_TABLE_SIDE, NEW_ROW_HEIGHT, TableStyle, new_table_shape};
use aster_slides::{
    Arrow, ArrowKind, ArrowSize, Fill, Frame, Geometry, Outline, Role, Shape, Slide, Table,
    TextBody,
};

use super::{INCH, NewShape, Selection, shape_body};
use crate::slide_view::SlideView;

/// What an edit closure of [`SlideView::edit_slide_at`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlideEdit {
    /// Nothing changed: no step is made.
    Unchanged,
    /// The slide changed.
    Changed,
    /// The slide changed, and this shape (by index in the slide) is the
    /// one: it is selected, and a text box or a table that fits its text is
    /// fitted to it.
    Shape(usize),
}

impl SlideView {
    /// Whether a tool may change the deck now: there are slides, no input
    /// method is composing and no slide show runs.
    pub fn can_assist(&self) -> bool {
        self.count() > 0 && self.can_assist_deck()
    }

    /// Whether a tool may change the list of slides now: no input method is
    /// composing and no slide show runs (an empty deck is fine).
    pub fn can_assist_deck(&self) -> bool {
        !self.is_composing() && !self.presenting
    }

    /// Change slide `index` in one step of undo. `f` gets a copy of the slide
    /// and the slide size (EMU) and says what it did. `false` when nothing
    /// changed, there is no such slide or [`Self::can_assist`] is false.
    pub fn edit_slide_at(
        &mut self,
        index: usize,
        f: impl FnOnce(&mut Slide, (i64, i64)) -> SlideEdit,
    ) -> bool {
        if !self.can_assist() || index >= self.count() {
            return false;
        }
        let keep = self.current;
        let kept = self.selection.clone();
        if keep != index {
            self.current = index;
            self.selection = Selection::None;
        }
        let mut outcome = SlideEdit::Unchanged;
        let done = self.edit(None, |slide, selection, size| {
            outcome = f(slide, size);
            if let SlideEdit::Shape(shape) = outcome {
                *selection = Selection::Shape(shape);
            }
            outcome != SlideEdit::Unchanged
        });
        if keep != index {
            self.current = keep;
            self.selection = if done { Selection::None } else { kept };
        } else if done && !matches!(outcome, SlideEdit::Shape(_)) {
            self.selection = Selection::None;
        }
        self.touch();
        done
    }

    /// Change the list of slides in one step of undo (add, delete, move,
    /// copy). `f` gets the slides and the index of the current one, which it
    /// may change. `false` when `f` returned false or
    /// [`Self::can_assist_deck`] is false.
    pub fn edit_deck_with(&mut self, f: impl FnOnce(&mut Vec<Slide>, &mut usize) -> bool) -> bool {
        if !self.can_assist_deck() {
            return false;
        }
        let done = self.edit_deck(f);
        self.touch();
        done
    }

    /// Add a new shape of `kind` to slide `index`, in `frame` (EMU) or in the
    /// middle of the slide, looking as the toolbar's shapes do; `fill` may
    /// change it (give it its text) before it goes in, in the same step.
    /// The index of the new shape in the slide, or `None` when it was not
    /// added.
    pub fn add_shape_to(
        &mut self,
        index: usize,
        kind: NewShape,
        frame: Option<Frame>,
        fill: impl FnOnce(&mut Shape),
    ) -> Option<usize> {
        let mut made = None;
        let done = self.edit_slide_at(index, |slide, (w, h)| {
            let look = slide.look.clone();
            let (width, height) = match kind {
                NewShape::TextBox => (4.0 * INCH, 0.5 * INCH),
                NewShape::Line | NewShape::Arrow => (3.0 * INCH, 0.0),
                NewShape::Preset(name) if aster_shapes::is_connector(name) => (2.0 * INCH, INCH),
                _ => (2.0 * INCH, 1.5 * INCH),
            };
            let (width, height) = (width as i64, height as i64);
            let frame =
                frame.unwrap_or(Frame::new((w - width) / 2, (h - height) / 2, width, height));
            let geometry = match kind {
                NewShape::TextBox | NewShape::Rect => Geometry::Rect,
                NewShape::RoundRect => Geometry::RoundRect,
                NewShape::Ellipse => Geometry::Ellipse,
                NewShape::Line | NewShape::Arrow => Geometry::Line,
                NewShape::Triangle => Geometry::Other("triangle".to_owned()),
                NewShape::RightArrow => Geometry::Other("rightArrow".to_owned()),
                NewShape::Preset("straightConnector1" | "line") => Geometry::Line,
                NewShape::Preset("rect") => Geometry::Rect,
                NewShape::Preset("roundRect") => Geometry::RoundRect,
                NewShape::Preset("ellipse") => Geometry::Ellipse,
                NewShape::Preset(name) if aster_shapes::is_preset(name) => {
                    Geometry::Other(name.to_owned())
                }
                #[allow(unreachable_patterns)]
                _ => Geometry::Rect,
            };
            let mut shape = Shape::new(frame, geometry, Role::Shape);
            match kind {
                NewShape::TextBox => {
                    let mut body = TextBody {
                        grow: true,
                        levels: Some(look.text.clone()),
                        ..TextBody::default()
                    };
                    body.ensure_paragraph();
                    shape.text = Some(body);
                }
                NewShape::Line | NewShape::Arrow => {
                    let mut line = Outline::new(look.accent, 12_700);
                    if kind == NewShape::Arrow {
                        line.tail = Some(Arrow {
                            kind: ArrowKind::Triangle,
                            width: ArrowSize::Medium,
                            length: ArrowSize::Medium,
                        });
                    }
                    shape.line = Some(line);
                }
                NewShape::Preset(name) if aster_shapes::is_connector(name) => {
                    shape.line = Some(Outline::new(look.accent, 12_700));
                }
                _ => {
                    shape.fill = Some(Fill::Solid(look.accent));
                    shape.line = Some(Outline::new(look.accent_line, 12_700));
                    shape.text = Some(shape_body(&look, true));
                }
            }
            fill(&mut shape);
            slide.shapes.push(shape);
            let at = slide.shapes.len() - 1;
            made = Some(at);
            SlideEdit::Shape(at)
        });
        done.then_some(made).flatten()
    }

    /// Add a table of `rows` by `columns` (each 1 to 75) to slide `index`, in
    /// PowerPoint's default style, at `frame` (EMU; its width and height
    /// give the table's size) or centred; `fill` may change it before it
    /// goes in. The index of the new shape, or `None`.
    pub fn add_table_to(
        &mut self,
        index: usize,
        rows: usize,
        columns: usize,
        frame: Option<Frame>,
        fill: impl FnOnce(&mut Table),
    ) -> Option<usize> {
        if !(1..=MAX_TABLE_SIDE).contains(&rows) || !(1..=MAX_TABLE_SIDE).contains(&columns) {
            return None;
        }
        let mut made = None;
        let done = self.edit_slide_at(index, |slide, (w, h)| {
            let look = slide.look.clone();
            let style = TableStyle::medium_style_2(look.accent, look.on_accent, [0, 0, 0, 0xFF]);
            let (width, height) = match frame {
                Some(f) => (f.width.max(1), f.height.max(1)),
                None => (w * 4 / 5, (rows as i64 * NEW_ROW_HEIGHT).min(h * 4 / 5)),
            };
            let Some(mut table) = Table::new_table(rows, columns, (width, height), style, &look)
            else {
                return SlideEdit::Unchanged;
            };
            fill(&mut table);
            let mut shape = new_table_shape(table, (w, h));
            if let Some(f) = frame {
                shape.frame.x = f.x;
                shape.frame.y = f.y;
            }
            slide.shapes.push(shape);
            let at = slide.shapes.len() - 1;
            made = Some(at);
            SlideEdit::Shape(at)
        });
        done.then_some(made).flatten()
    }

    /// The text selected in a shape or a cell of the current slide; empty
    /// for a caret or another kind of selection.
    pub fn selected_text(&self) -> String {
        match self.selection {
            Selection::Text {
                shape,
                anchor,
                caret,
                ..
            } if anchor != caret => self
                .body(shape)
                .map(|body| body.text_in(anchor, caret))
                .unwrap_or_default(),
            _ => String::new(),
        }
    }
}

impl SlideView {
    /// For the tools `replace_selection` and `insert_text`: put `text` in
    /// place of the text selected in a shape or a table cell of the current
    /// slide, or at its caret, as one step of undo of its own (it is never
    /// joined with the user's typing). `Ok(true)` when a range was replaced,
    /// `Ok(false)` when the text went in at a caret. A selection of whole
    /// shapes or cells is refused: the tools never guess which text of a
    /// shape is meant.
    pub fn assist_type(&mut self, text: &str) -> Result<bool, &'static str> {
        if text.is_empty() {
            return Err("there is no text to put in");
        }
        if !self.can_assist() {
            return Err("the presentation cannot be changed just now");
        }
        let Selection::Text {
            shape,
            cell,
            anchor,
            caret,
        } = self.selection.clone()
        else {
            return Err(
                "no text is selected or has the caret; use set_slide_text to change a shape's text",
            );
        };
        let replaced = anchor != caret;
        let text = text.to_owned();
        let done = self.edit(None, move |slide, selection, _| {
            let Some(body) = super::tables::text_of_mut(slide, shape, cell) else {
                return false;
            };
            let from = body.delete(anchor, caret);
            let at = body.insert(from, &text);
            *selection = Selection::Text {
                shape,
                cell,
                anchor: at,
                caret: at,
            };
            true
        });
        self.touch();
        if done {
            Ok(replaced)
        } else {
            Err("the text could not be put in there")
        }
    }
}
