//! Preparing a copied fragment for another document.
//!
//! [`fragment`](super::fragment) keeps the source (the bytes of the file)
//! of drawings, rubies and page numbers, so that pasting into the same
//! document can write those bytes again. In another document those bytes do
//! not exist. The saver then writes the run from the model, and for some
//! kinds it cannot: such a run would be left out of the saved file without a
//! word. [`for_other_document`] takes out what the saver cannot write, so
//! that what is pasted is what is saved.

use std::sync::Arc;

use super::image_format;
use crate::graphic::{BoxShape, Geometry, Graphic};
use crate::{
    Block, Cell, Drawing, DrawingContent, Inline, Paragraph, Row, Run, Table, TextBox, TextDir,
};

/// What [`for_other_document`] made.
#[derive(Clone, Debug, PartialEq)]
pub struct Foreign {
    /// The paragraphs that can be pasted; empty when nothing is left.
    pub blocks: Vec<Block>,
    /// How many objects were left out (also those inside text boxes).
    pub removed: usize,
}

/// `blocks` (a copied fragment) made ready to be pasted into a document
/// other than the one it was copied from: every `source` is cleared (of runs,
/// paragraphs and tables, text boxes' content included) and what the saver
/// cannot write from the model is left out and counted. The rule mirrors
/// `run_from_model` of `aster-ooxml`'s `docx_save` and the functions it calls:
///
/// - Text, tabs, breaks and page-number fields (`PAGE`, `NUMPAGES`,
///   `SECTIONPAGES`) stay; markers are dropped without being counted (they are
///   not content).
/// - A picture stays when its bytes are in a format the saver stores
///   ([`image_format`]); otherwise it is left out (`picture_xml`).
/// - A text box stays when it is horizontal (the saver writes `vert="horz"`
///   only) and its shape, if it has one, is a preset one with a plain fill; its
///   content is prepared the same way.
/// - A shape made by `insert_shape` stays when it has a preset outline and a
///   plain fill (`geometry_xml` writes a custom outline as a rectangle and a
///   gradient or picture fill as its first colour, which is not what the
///   user copied).
/// - A group, a canvas, a diagram, a chart and a drawing of kind `Other` are
///   left out: the saver has nothing to write them from.
/// - A ruby stays as its base text, as ordinary text; the reading is lost
///   (not counted: the text is still there).
/// - A footnote or endnote reference is left out: the note it refers to is in
///   the other document, so nothing there answers to it.
///
/// A kept drawing loses its `vml` mark: it is written as DrawingML. When
/// something was left out and no run is left in any paragraph, `blocks` is
/// empty (nothing to paste).
pub fn for_other_document(blocks: &[Block]) -> Foreign {
    let mut removed = 0;
    let mut out = clean_blocks(blocks, &mut removed);
    let any_run = out
        .iter()
        .filter_map(Block::as_paragraph)
        .any(|p| !p.runs.is_empty());
    if removed > 0 && !any_run {
        out.clear();
    }
    Foreign {
        blocks: out,
        removed,
    }
}

fn clean_blocks(blocks: &[Block], removed: &mut usize) -> Vec<Block> {
    blocks
        .iter()
        .map(|block| match block {
            Block::Paragraph(p) => Block::paragraph(clean_paragraph(p, removed)),
            Block::Table(t) => Block::table(clean_table(t, removed)),
        })
        .collect()
}

fn clean_table(table: &Table, removed: &mut usize) -> Table {
    let mut copy = table.clone();
    copy.source = None;
    copy.rows = table
        .rows
        .iter()
        .map(|row| {
            let mut row: Row = row.clone();
            row.source = None;
            row.cells = row
                .cells
                .iter()
                .map(|cell| {
                    let mut cell: Cell = cell.clone();
                    cell.source = None;
                    cell.blocks = clean_blocks(&cell.blocks, removed);
                    cell
                })
                .collect();
            row
        })
        .collect();
    copy
}

fn clean_paragraph(p: &Paragraph, removed: &mut usize) -> Paragraph {
    let mut copy = p.clone();
    copy.source = None;
    copy.runs = p
        .runs
        .iter()
        .filter_map(|run| clean_run(run, removed))
        .collect();
    copy
}

fn clean_run(run: &Run, removed: &mut usize) -> Option<Run> {
    let mut run = run.clone();
    run.source = None;
    match &run.kind {
        Inline::Marker => return None,
        Inline::Footnote(_) | Inline::Endnote(_) => {
            *removed += 1;
            return None;
        }
        Inline::Ruby(_) => run.kind = Inline::Text,
        Inline::Drawing(drawing) => match clean_drawing(drawing, removed) {
            Some(drawing) => run.kind = Inline::Drawing(Arc::new(drawing)),
            None => {
                *removed += 1;
                return None;
            }
        },
        _ => {}
    }
    Some(run)
}

fn shape_written(shape: &BoxShape) -> bool {
    matches!(shape.look.geometry, Geometry::Preset { .. }) && !shape.fill_other
}

fn clean_drawing(drawing: &Drawing, removed: &mut usize) -> Option<Drawing> {
    let mut copy = drawing.clone();
    copy.vml = false;
    match &drawing.content {
        DrawingContent::Picture(picture) => {
            image_format(&picture.image)?;
        }
        DrawingContent::TextBox(text_box) => {
            if text_box.direction != TextDir::Horizontal
                || text_box.shape.as_deref().is_some_and(|s| !shape_written(s))
            {
                return None;
            }
            copy.content = DrawingContent::TextBox(TextBox {
                blocks: clean_blocks(&text_box.blocks, removed),
                ..text_box.clone()
            });
            return Some(copy);
        }
        DrawingContent::Graphic(Graphic::Shape(shape)) if shape_written(shape) => {}
        _ => return None,
    };
    Some(copy)
}
