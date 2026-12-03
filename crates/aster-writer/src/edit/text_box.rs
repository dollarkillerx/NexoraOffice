//! Text boxes as objects: making one, and which drawing is a box the
//! editor can select.
//!
//! What a box can be given afterwards (a size, a place, a layout, a side for
//! the text) is what any drawing can: [`super::resize_drawing`],
//! [`super::move_floating_drawing`], [`super::set_picture_layout`],
//! [`super::set_wrap_side`]. Taking one away is deleting its object
//! character.

use std::sync::Arc;

use super::{drawing_at, drawing_editable, insert_index, snap};
use crate::{
    Block, Border, BorderStyle, Document, Drawing, DrawingContent, Float, FloatAt, FloatAxis,
    FloatFrom, Inline, Paragraph, Pos, Run, StoryId, TextBox, Wrap, WrapText,
};

/// The size of a new text box: 5 cm by 2.5 cm, in EMU.
pub const TEXT_BOX_SIZE: (i64, i64) = (1_800_000, 900_000);

/// What a text box has between its outline and its text unless the file
/// says otherwise: Word's tenth of an inch at the sides, a twentieth above
/// and below (EMU).
const INSETS: [i64; 4] = [91_440, 45_720, 91_440, 45_720];

/// The room kept clear around a text box that text wraps around: Word's
/// own, an eighth of an inch at the sides.
const WRAP_DISTANCE: [i64; 4] = [114_300, 0, 114_300, 0];

/// The story of the text box whose object character starts at `at` (just
/// before it), in the paragraph `at` is in. `None` where the drawing there
/// is no text box, or one that cannot be addressed (inside another box).
pub fn text_box_story_at(doc: &Document, at: &Pos) -> Option<StoryId> {
    let drawing = drawing_at(doc, at)?;
    if !matches!(drawing.content, DrawingContent::TextBox(_)) {
        return None;
    }
    doc.text_box_sites_in(at.path.story)
        .into_iter()
        .find(|site| site.host == at.path && site.offset == at.offset)
        .map(|site| site.id)
}

/// Whether the drawing at `at` is a text box the editor can select as an
/// object: one of the body or of a header or footer (those of notes are
/// not), that can be addressed, and was not read from VML
/// ([`drawing_editable`]).
pub fn can_select_text_box(doc: &Document, at: &Pos) -> bool {
    (at.path.story.is_body() || at.path.story.is_marginal())
        && drawing_at(doc, at).is_some_and(drawing_editable)
        && text_box_story_at(doc, at).is_some()
}

/// Whether [`insert_text_box`] works at `at`: in a paragraph of the body
/// that is not in a table.
pub fn can_insert_text_box(doc: &Document, at: &Pos) -> bool {
    at.path.story.is_body() && at.path.in_cell().is_none() && doc.paragraph(&at.path).is_some()
}

/// Put a new text box in the paragraph at `at`, anchored at that place: a
/// floating box 5 cm by 2.5 cm ([`TEXT_BOX_SIZE`]), square wrap with the
/// text on both sides and the room Word keeps clear, its left edge at the
/// character and its top at the top of the line, a 0.75 point black
/// outline, no fill, fitting its text, with one empty paragraph. The
/// paragraph's text keeps its characters (the box is one object character
/// in it). Returns the story of the box; its start is where the caret goes.
/// `None` where [`can_insert_text_box`] says no.
pub fn insert_text_box(doc: &mut Document, at: &Pos) -> Option<StoryId> {
    if !can_insert_text_box(doc, at) {
        return None;
    }
    let p = doc.paragraph_mut(&at.path)?;
    let offset = snap(p, at.offset, false);
    let mut look = p.base.clone();
    look.size = p.look_at(offset).size;
    let inner = Paragraph {
        runs: Vec::new(),
        base: look.clone(),
        mark: look.clone(),
        ..Paragraph::default()
    };
    let drawing = Drawing {
        size: TEXT_BOX_SIZE,
        content: DrawingContent::TextBox(TextBox {
            blocks: vec![Block::paragraph(inner)],
            fill: None,
            line: Some(Border {
                style: BorderStyle::Single,
                width: 0.75,
                color: Some([0, 0, 0, 255]),
                space: 0.0,
            }),
            insets: INSETS,
            autofit: true,
            shape: None,
            direction: Default::default(),
        }),
        float: Some(Float {
            x: FloatAxis {
                from: FloatFrom::Text,
                at: FloatAt::Offset(0),
            },
            y: FloatAxis {
                from: FloatFrom::Text,
                at: FloatAt::Offset(0),
            },
            wrap: Wrap::Square,
            wrap_text: WrapText::BothSides,
            behind: false,
            distance: WRAP_DISTANCE,
            polygon: None,
        }),
        alt: None,
        vml: false,
    };
    let run = Run::object(Inline::Drawing(Arc::new(drawing)), look);
    let index = insert_index(p, offset);
    p.runs.insert(index, run);
    text_box_story_at(doc, &Pos::new(at.path.clone(), offset))
}
