//! Links on the text of table cells in a PDF export: each linked run of a
//! cell is a link area on the page, as the runs of a shape's text are.

use aster_slides::Shape;
use vello_cpu::kurbo::{Affine, Rect};

use super::export::{PdfLink, bounds_of, push_link, target_of};
use super::{LaidCell, SlideView, anchor_shift, lay_out_paragraphs};

impl SlideView {
    /// Add the links of the text in the cells of table `shape` to `links`.
    /// `cells` are laid out in the table's `frame`; the text of a cell with
    /// a link is laid out once more here (a cell without one costs
    /// nothing) to find where its runs are.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn pdf_cell_links(
        &mut self,
        shape: &Shape,
        cells: &[LaidCell],
        frame: Rect,
        transform: Affine,
        px_per_emu: f64,
        page: Rect,
        links: &mut Vec<PdfLink>,
    ) {
        let Some(table) = &shape.table else {
            return;
        };
        for cell in cells {
            let Some(source) = table
                .rows
                .get(cell.at.0)
                .and_then(|row| row.cells.get(cell.at.1))
            else {
                continue;
            };
            let Some(body) = &source.text else {
                continue;
            };
            let linked = |run: &aster_slides::Run| run.link.as_ref().and_then(target_of);
            if !body
                .paragraphs
                .iter()
                .any(|p| p.runs.iter().any(|r| linked(r).is_some()))
            {
                continue;
            }
            let rect = cell.rect + frame.origin().to_vec2();
            let (_, paras, used) =
                lay_out_paragraphs(&mut self.shaper, body, rect.width(), px_per_emu);
            let shift = anchor_shift(body, rect.height(), used, px_per_emu);
            for (para, source) in paras.iter().zip(&body.paragraphs) {
                let Some(laid) = &para.laid else {
                    continue;
                };
                let mut start = 0;
                for run in &source.runs {
                    let end = start + run.text.len();
                    if let Some(target) = linked(run) {
                        for r in laid.rects(start..end) {
                            let local = Rect::new(
                                rect.x0 + para.x + f64::from(r[0]),
                                rect.y0 + para.y + shift + f64::from(r[1]),
                                rect.x0 + para.x + f64::from(r[2]),
                                rect.y0 + para.y + shift + f64::from(r[3]),
                            );
                            // Only what shows in the cell is a link.
                            let local = local.intersect(rect);
                            if local.width() > 0.0 && local.height() > 0.0 {
                                push_link(links, bounds_of(transform, local), &target, page);
                            }
                        }
                    }
                    start = end;
                }
            }
        }
    }
}
