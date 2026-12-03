//! The anchor mark: with a floating picture or text box selected, a small
//! anchor in the left margin beside the first line of the paragraph the
//! object is anchored to. It is drawn whether or not formatting marks are
//! shown (Word draws it for a selected object either way); it is an overlay
//! of the view, not part of the layout, and not in the PDF.

use super::DocView;

/// Where the anchor mark of the selected object goes, in the points of its
/// page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnchorMark {
    pub page: usize,
    /// The mark's left edge.
    pub x: f32,
    /// The baseline of the anchor paragraph's first line.
    pub baseline: f32,
    /// The height the mark is drawn at, the line's.
    pub size: f32,
}

/// How far left of the text margin the mark is, points.
const OFFSET: f32 = 15.0;

impl DocView {
    /// The anchor mark of the selected object: `None` unless a floating
    /// picture or text box is selected and its anchor paragraph is laid out.
    pub fn anchor_mark(&self) -> Option<AnchorMark> {
        let info = self.selected_object().filter(|info| !info.inline)?;
        let start = aster_writer::Pos::new(info.pos.path.clone(), 0);
        let caret = self
            .layout
            .caret_on(self.page_for(start.path.story), &start)?;
        let margin = self.layout.page_info(caret.page)?.margin;
        let size = (caret.height / 1.2).clamp(6.0, 24.0);
        Some(AnchorMark {
            page: caret.page,
            x: (margin.x0 - OFFSET).max(1.0),
            baseline: caret.top + caret.height * 0.8,
            size,
        })
    }

    /// Draw the anchor mark on page `index`, whose rectangle is `page`.
    pub(super) fn draw_anchor(&mut self, index: usize, page: vello_cpu::kurbo::Rect, ppp: f64) {
        let Some(mark) = self.anchor_mark().filter(|m| m.page == index) else {
            return;
        };
        crate::mark_paint::draw_anchor(
            &mut self.ctx,
            page.x0 + f64::from(mark.x) * ppp,
            page.y0 + f64::from(mark.baseline) * ppp,
            f64::from(mark.size) * ppp,
        );
    }
}
