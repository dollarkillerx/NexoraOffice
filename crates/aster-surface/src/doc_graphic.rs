//! What the page painter and the PDF writer share for the graphics of a
//! Writer page: paths of shapes as Bézier paths and charts as pixels.
//!
//! A chart is drawn by the workbook chart code from the values its part
//! saved (the embedded workbook is not opened), into a pixmap of its own
//! size, and the pixmap is put on the page. The page painter draws it at
//! the pixels it is shown in and keeps it while the size stays; the PDF
//! embeds it at [`PDF_PIXELS_PER_POINT`] pixels to the point.

use std::collections::HashMap;
use std::sync::Arc;

use aster_layout::ShapeItem;
use aster_shapes::Cmd;
use aster_sheets::Workbook;
use aster_sheets::chart::Chart;
use aster_text::Shaper;
use vello_cpu::kurbo::BezPath;
use vello_cpu::{Pixmap, Resources};

use crate::chart_draw::{self, ChartStyle, ChartTexts};
use crate::sheet_view::ChartWords;

/// Pixels to the point of a chart embedded in a PDF (216 dpi).
pub(crate) const PDF_PIXELS_PER_POINT: f64 = 3.0;
/// Drawn charts kept at most, bytes.
const PIXEL_LIMIT: usize = 128 << 20;

/// The path of a shape item in device space: points scaled by `scale` and
/// moved by `(ox, oy)` pixels.
pub(crate) fn bez_path(shape: &ShapeItem, ox: f64, oy: f64, scale: f64) -> BezPath {
    let at = |p: (f64, f64)| {
        (
            ox + (f64::from(shape.at.0) + p.0) * scale,
            oy + (f64::from(shape.at.1) + p.1) * scale,
        )
    };
    let mut path = BezPath::new();
    let mut open = false;
    for cmd in shape.cmds.iter() {
        match *cmd {
            Cmd::Move(p) => {
                path.move_to(at(p));
                open = true;
            }
            Cmd::Line(p) if open => path.line_to(at(p)),
            Cmd::Quad(a, p) if open => path.quad_to(at(a), at(p)),
            Cmd::Cubic(a, b, p) if open => path.curve_to(at(a), at(b), at(p)),
            Cmd::Close if open => path.close_path(),
            // A path that does not start with a move has no start.
            _ => {}
        }
    }
    path
}

/// Charts drawn for pages, with the fonts and words they are drawn with.
/// A chart kept alive with the pixels drawn from it.
type Cached = (Arc<Chart>, Arc<Pixmap>);

#[derive(Default)]
pub(crate) struct ChartCache {
    shaper: Option<Shaper>,
    resources: Resources,
    words: ChartWords,
    /// By the chart (its address, which the entry keeps alive) and size.
    pixels: HashMap<(usize, u16, u16), Cached>,
    bytes: usize,
}

impl ChartCache {
    pub(crate) fn set_words(&mut self, words: ChartWords) {
        if words != self.words {
            self.words = words;
            self.pixels.clear();
            self.bytes = 0;
        }
    }

    /// The chart drawn on white paper in `width` by `height` pixels, one
    /// point being `scale` pixels.
    pub(crate) fn pixmap(
        &mut self,
        chart: &Arc<Chart>,
        width: f64,
        height: f64,
        scale: f64,
    ) -> Arc<Pixmap> {
        let side = |v: f64| v.round().clamp(1.0, chart_draw::MAX_SIDE) as u16;
        let (w, h) = (side(width), side(height));
        let key = (Arc::as_ptr(chart) as usize, w, h);
        if let Some((_, found)) = self.pixels.get(&key) {
            return found.clone();
        }
        let drawn = Workbook::default().resolve_chart(chart);
        let shaper = self.shaper.get_or_insert_with(|| {
            let mut shaper = Shaper::new();
            shaper.set_han_fallbacks(&crate::text_surface::HAN_FALLBACK_FAMILIES);
            shaper
        });
        let style = ChartStyle {
            background: [0xff; 4],
            text: [0x26, 0x26, 0x26, 0xff],
            label: [0x59, 0x59, 0x59, 0xff],
            grid: [0xd9, 0xd9, 0xd9, 0xff],
        };
        let pixels = Arc::new(chart_draw::render_chart(
            shaper,
            &mut self.resources,
            &drawn,
            (w, h),
            scale.max(0.1) as f32,
            &style,
            &ChartTexts {
                series: &self.words.series,
                title: &self.words.title,
                not_shown: &self.words.not_shown,
                increase: &self.words.increase,
                decrease: &self.words.decrease,
                total: &self.words.total,
            },
        ));
        let bytes = usize::from(w) * usize::from(h) * 4;
        if self.bytes + bytes > PIXEL_LIMIT {
            self.pixels.clear();
            self.bytes = 0;
        }
        self.bytes += bytes;
        self.pixels.insert(key, (chart.clone(), pixels.clone()));
        pixels
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use aster_shapes::Cmd;

    use super::*;

    #[test]
    fn a_path_is_scaled_and_moved() {
        let shape = ShapeItem {
            at: (1.0, 2.0),
            cmds: Arc::from(vec![
                Cmd::Move((0.0, 0.0)),
                Cmd::Line((10.0, 0.0)),
                Cmd::Close,
            ]),
            fill: None,
            stroke: None,
            bounds: aster_layout::Rect::default(),
        };
        let path = bez_path(&shape, 100.0, 200.0, 2.0);
        let bounds = vello_cpu::kurbo::Shape::bounding_box(&path);
        assert_eq!((bounds.x0, bounds.y0, bounds.x1), (102.0, 204.0, 122.0));
    }
}
