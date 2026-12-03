//! Formatting marks: the pilcrow at the end of a paragraph, dots for spaces,
//! arrows for tabs and line breaks, dotted lines with a label at page,
//! column and section breaks.
//!
//! They are display items only (see [`MarkItem`]): nothing about the flow
//! depends on them, so a layout with marks has every line, page and caret
//! where the one without has it. The one exception is hidden text: with
//! marks on it is shown (dotted underline) and takes room, with marks off it
//! takes none. They are put in the display list only when
//! the [`Layouter`](crate::Layouter) was asked with
//! [`set_marks`](crate::Layouter::set_marks).

use std::ops::Range;
use std::sync::Arc;

use aster_text::{FormatMarkKind, Style};
use aster_writer::{Break, SectionStart};

use crate::cx::{Cx, EmitCtx, Out, ParaEntry};
use crate::display::{Item, MARK_COLOR, MarkItem, MarkKind, TextItem};

/// The text on the dotted line of each kind of break. The layout has no
/// words of its own: whoever shows the marks translates them. An empty label
/// gives a dotted line without text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MarkLabels {
    pub page_break: String,
    pub column_break: String,
    pub section_next_page: String,
    pub section_continuous: String,
    pub section_even_page: String,
    pub section_odd_page: String,
    pub section_next_column: String,
}

impl MarkLabels {
    fn of(&self, kind: MarkKind) -> &str {
        match kind {
            MarkKind::PageBreak => &self.page_break,
            MarkKind::ColumnBreak => &self.column_break,
            MarkKind::SectionBreak(SectionStart::NextPage) => &self.section_next_page,
            MarkKind::SectionBreak(SectionStart::Continuous) => &self.section_continuous,
            MarkKind::SectionBreak(SectionStart::EvenPage) => &self.section_even_page,
            MarkKind::SectionBreak(SectionStart::OddPage) => &self.section_odd_page,
            MarkKind::SectionBreak(SectionStart::NextColumn) => &self.section_next_column,
            _ => "",
        }
    }
}

/// Space kept between the label and the dots, points.
const LABEL_GAP: f32 = 4.0;

impl Cx<'_> {
    /// The label `text` laid out at `size`, kept for the next time.
    fn mark_label(&mut self, text: &str, size: f32) -> Arc<aster_text::Paragraph> {
        let key = (text.to_owned(), size.to_bits());
        if let Some(found) = self.lay.mark_cache.get(&key) {
            return found.clone();
        }
        let laid = Arc::new(self.lay.shaper.lay_out(&aster_text::Spec {
            text,
            base: Style {
                family: aster_text::Family::SystemUi,
                size,
                color: MARK_COLOR,
                bold: false,
                italic: false,
                underline: false,
                strike: false,
                rise: 0.0,
            },
            spans: &[],
            language: "en",
            width: None,
            scale: 1.0,
            line_height: 1.0,
            align: aster_text::Align::Start,
            rules: aster_text::Rules::for_language("en"),
        }));
        // A handful of labels at a handful of sizes.
        if self.lay.mark_cache.len() < 64 {
            self.lay.mark_cache.insert(key, laid.clone());
        }
        laid
    }

    /// A dotted line from `x0` to the end of the text width `x1` on the
    /// baseline `baseline`.
    fn break_mark(&mut self, kind: MarkKind, x0: f32, x1: f32, baseline: f32, size: f32) -> Item {
        let width = (x1 - x0).max(0.0);
        let text = self.lay.mark_labels.of(kind).to_owned();
        let label = if text.is_empty() {
            None
        } else {
            let laid = self.mark_label(&text, (size * 0.75).clamp(6.0, 9.0));
            let w = laid.width();
            (w + 2.0 * LABEL_GAP <= width).then(|| TextItem {
                x: x0 + (width - w) / 2.0,
                y: baseline - laid.lines().first().map_or(0.0, |l| l.baseline),
                lines: 0..laid.lines().len().max(1),
                paragraph: laid,
                turn: crate::display::Turn::None,
                upright: false,
            })
        };
        Item::Mark(MarkItem {
            kind,
            x: x0,
            baseline,
            width,
            size,
            label,
        })
    }

    /// The marks of lines `lines` of a paragraph whose origin is `(x, y)`.
    /// `cell_end` says the paragraph's end is the end of a table cell.
    #[allow(clippy::too_many_arguments)]
    pub fn emit_marks(
        &mut self,
        entry: &ParaEntry,
        lines: &Range<usize>,
        x: f32,
        y: f32,
        cell_end: bool,
        ec: &EmitCtx,
        out: &mut Out<'_>,
    ) {
        if !self.lay.marks {
            return;
        }
        let shaped = &entry.shaped;
        let right = ec.column.x1;
        let mut items = Vec::new();
        for mark in shaped.paragraph.format_marks(lines.clone()) {
            let (mx, baseline) = (x + mark.x, y + mark.baseline);
            let kind = match mark.kind {
                FormatMarkKind::Space => MarkKind::Space,
                FormatMarkKind::NoBreakSpace => MarkKind::NoBreakSpace,
                FormatMarkKind::Tab => MarkKind::Tab,
                FormatMarkKind::LineBreak => {
                    let kind = shaped
                        .breaks
                        .iter()
                        .find(|(offset, _)| *offset == mark.offset)
                        .map(|(_, kind)| *kind);
                    match kind {
                        Some(Break::Page) => {
                            items.push(self.break_mark(
                                MarkKind::PageBreak,
                                mx,
                                right,
                                baseline,
                                mark.size,
                            ));
                            continue;
                        }
                        Some(Break::Column) => {
                            items.push(self.break_mark(
                                MarkKind::ColumnBreak,
                                mx,
                                right,
                                baseline,
                                mark.size,
                            ));
                            continue;
                        }
                        _ => MarkKind::LineBreak,
                    }
                }
                FormatMarkKind::End => {
                    if let Some(section) = &entry.para.section {
                        // The paragraph that ends a section: its mark is
                        // the section break.
                        let start = self
                            .section_breaks
                            .iter()
                            .find(|(ptr, _)| *ptr == Arc::as_ptr(section) as usize)
                            .map(|(_, start)| *start);
                        if let Some(start) = start {
                            items.push(self.break_mark(
                                MarkKind::SectionBreak(start),
                                mx,
                                right,
                                baseline,
                                mark.size,
                            ));
                            continue;
                        }
                    }
                    if cell_end {
                        MarkKind::CellEnd
                    } else {
                        MarkKind::Paragraph
                    }
                }
            };
            items.push(Item::Mark(MarkItem {
                kind,
                x: mx,
                baseline,
                width: mark.width,
                size: mark.size,
                label: None,
            }));
        }
        out.layers.body.extend(items);
    }
}
