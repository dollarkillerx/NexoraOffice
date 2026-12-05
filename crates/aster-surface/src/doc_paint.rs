//! Painting a laid-out Writer page.
//!
//! A page is white paper with dark text whatever the application's theme, as
//! slides and PDF pages are. [`DocPainter`] draws the display list of one
//! [`aster_layout::Page`] onto a `vello_cpu` context at a position and scale
//! (zoom times device scale); glyphs are placed in device pixels at the
//! scaled font size, so hinting works at the size that is shown.

use std::sync::Arc;

use aster_layout::{Item, LeaderItem, Page, Rect as PageRect, RuleStyle};
use aster_text::Leader;
use vello_cpu::kurbo::{Affine, Line, Rect, Shape as _, Stroke};
use vello_cpu::peniko::{Color, Fill};
use vello_cpu::{Glyph, Pixmap, RenderContext, Resources};

use crate::doc_graphic::{ChartCache, bez_path};
use crate::glyphs::{self, Face};
use crate::picture::{ImageCache, draw_image};

const PAPER: [u8; 4] = [0xff, 0xff, 0xff, 0xff];
const PLACEHOLDER_FILL: [u8; 4] = [0xee, 0xee, 0xee, 0xff];
const PLACEHOLDER_LINE: [u8; 4] = [0x99, 0x99, 0x99, 0xff];

/// Rules whose end points differ by more than this (points) in both
/// directions are slanted.
const DIAGONAL_EPSILON: f32 = 0.01;

fn color(rgba: [u8; 4]) -> Color {
    Color::from_rgba8(rgba[0], rgba[1], rgba[2], rgba[3])
}

/// Draws pages. Keeps decoded pictures between pages.
#[derive(Default)]
pub struct DocPainter {
    resources: Resources,
    images: ImageCache,
    buffer: Vec<Glyph>,
    charts: ChartCache,
}

impl DocPainter {
    pub fn new() -> Self {
        Self::default()
    }

    /// The words charts write themselves (a series without a name, the note
    /// for parts that are not drawn).
    pub fn set_chart_words(&mut self, words: crate::sheet_view::ChartWords) {
        self.charts.set_words(words);
    }

    /// Paint `page` with its top-left corner at `(x, y)` device pixels, one
    /// point being `scale` pixels. Draws the paper, then the items.
    pub fn paint_page(&mut self, ctx: &mut RenderContext, page: &Page, x: f64, y: f64, scale: f64) {
        let s = scale;
        ctx.set_transform(Affine::IDENTITY);
        ctx.set_fill_rule(Fill::NonZero);
        ctx.set_paint(color(PAPER));
        ctx.fill_rect(&Rect::new(
            x,
            y,
            x + f64::from(page.width) * s,
            y + f64::from(page.height) * s,
        ));
        let mut pen = Pen {
            ctx,
            resources: &mut self.resources,
            images: &mut self.images,
            buffer: &mut self.buffer,
            charts: &mut self.charts,
            x,
            y,
            s,
            clips: 0,
        };
        pen.page_clip(page);
        for item in &page.items {
            pen.item(item);
        }
        while pen.clips > 0 {
            pen.ctx.pop_layer();
            pen.clips -= 1;
        }
    }

    /// Render a page alone onto a new pixmap, one point being `scale` pixels.
    pub fn render(&mut self, page: &Page, scale: f64) -> Pixmap {
        let width = (f64::from(page.width) * scale).ceil().clamp(1.0, 16_000.0) as u16;
        let height = (f64::from(page.height) * scale).ceil().clamp(1.0, 16_000.0) as u16;
        let mut ctx = crate::render_context(width, height);
        self.paint_page(&mut ctx, page, 0.0, 0.0, scale);
        ctx.flush();
        let mut pixmap = Pixmap::new(width, height);
        ctx.render(&mut pixmap, &mut self.resources);
        pixmap
    }

    /// The page as a PNG.
    pub fn encode_png(&mut self, page: &Page, scale: f64) -> Result<Vec<u8>, String> {
        self.render(page, scale)
            .into_png()
            .map_err(|e| e.to_string())
    }
}

struct Pen<'a> {
    ctx: &'a mut RenderContext,
    resources: &'a mut Resources,
    images: &'a mut ImageCache,
    buffer: &'a mut Vec<Glyph>,
    charts: &'a mut ChartCache,
    x: f64,
    y: f64,
    s: f64,
    clips: usize,
}

impl Pen<'_> {
    fn rect(&self, r: &PageRect) -> Rect {
        Rect::new(
            self.x + f64::from(r.x0) * self.s,
            self.y + f64::from(r.y0) * self.s,
            self.x + f64::from(r.x1) * self.s,
            self.y + f64::from(r.y1) * self.s,
        )
    }

    fn page_clip(&mut self, page: &Page) {
        let r = self.rect(&PageRect::new(0.0, 0.0, page.width, page.height));
        self.ctx.push_clip_layer(&r.to_path(0.1));
        self.clips += 1;
    }

    fn fill(&mut self, rect: Rect, rgba: [u8; 4]) {
        self.ctx.set_paint(color(rgba));
        self.ctx.fill_rect(&rect);
    }

    fn item(&mut self, item: &Item) {
        match item {
            Item::Fill { rect, color } => {
                let r = self.rect(rect);
                self.fill(r, *color);
            }
            Item::Rule {
                from,
                to,
                width,
                color,
                style,
            } => self.rule(*from, *to, *width, *color, *style),
            Item::Text(text) => self.text(text),
            Item::Leader(leader) => self.leader(leader),
            Item::Mark(mark) => {
                crate::mark_paint::draw_mark(self.ctx, mark, self.x, self.y, self.s);
                if let Some(label) = &mark.label {
                    self.text(label);
                }
            }
            Item::Picture(picture) => {
                let rect = self.rect(&picture.rect);
                match self.images.get(&picture.image) {
                    Some(pixmap) => {
                        self.ctx.push_clip_layer(&rect.to_path(0.1));
                        draw_image(
                            self.ctx,
                            &pixmap,
                            rect,
                            Some(picture.crop),
                            Affine::IDENTITY,
                        );
                        self.ctx.pop_layer();
                    }
                    None => self.placeholder(rect),
                }
            }
            Item::Frame(frame) => {
                let rect = self.rect(&frame.rect);
                if let Some(fill) = frame.fill {
                    self.fill(rect, fill);
                }
                if let Some((width, rgba)) = frame.line {
                    self.ctx.set_paint(color(rgba));
                    self.ctx
                        .set_stroke(Stroke::new((f64::from(width) * self.s).max(0.5)));
                    self.ctx.stroke_rect(&rect);
                }
            }
            Item::Shape(shape) => self.shape(shape),
            Item::Chart(chart) => {
                let rect = self.rect(&chart.rect);
                let pixels = self
                    .charts
                    .pixmap(&chart.chart, rect.width(), rect.height(), self.s);
                draw_image(self.ctx, &pixels, rect, None, Affine::IDENTITY);
            }
            Item::Placeholder { rect, .. } => {
                let rect = self.rect(rect);
                self.placeholder(rect);
            }
            Item::PushClip(rect) => {
                let rect = self.rect(rect);
                self.ctx.push_clip_layer(&rect.to_path(0.1));
                self.clips += 1;
            }
            Item::Object(_) => {}
            Item::PopClip => {
                if self.clips > 1 {
                    self.ctx.pop_layer();
                    self.clips -= 1;
                }
            }
        }
    }

    /// One path of a shape: filled, then stroked.
    fn shape(&mut self, shape: &aster_layout::ShapeItem) {
        let path = bez_path(shape, self.x, self.y, self.s);
        if let Some(fill) = shape.fill {
            self.ctx.set_paint(color(fill));
            self.ctx.fill_path(&path);
        }
        if let Some(line) = shape.stroke {
            let width = (f64::from(line.width) * self.s).max(0.5);
            let mut stroke = Stroke::new(width);
            let pattern = line.dash.pattern();
            if !pattern.is_empty() {
                stroke = stroke.with_dashes(0.0, pattern.iter().map(|p| p * width));
            }
            self.ctx.set_paint(color(line.color));
            self.ctx.set_stroke(stroke);
            self.ctx.stroke_path(&path);
        }
    }

    fn placeholder(&mut self, rect: Rect) {
        self.fill(rect, PLACEHOLDER_FILL);
        self.ctx.set_paint(color(PLACEHOLDER_LINE));
        self.ctx.set_stroke(Stroke::new((self.s * 0.75).max(1.0)));
        self.ctx.stroke_rect(&rect);
        for (a, b) in [
            ((rect.x0, rect.y0), (rect.x1, rect.y1)),
            ((rect.x0, rect.y1), (rect.x1, rect.y0)),
        ] {
            self.ctx.stroke_path(&Line::new(a, b).to_path(0.1));
        }
    }

    fn rule(
        &mut self,
        from: (f32, f32),
        to: (f32, f32),
        width: f32,
        rgba: [u8; 4],
        style: RuleStyle,
    ) {
        let w = (f64::from(width) * self.s).max(1.0);
        let (x0, y0) = (
            self.x + f64::from(from.0) * self.s,
            self.y + f64::from(from.1) * self.s,
        );
        let (x1, y1) = (
            self.x + f64::from(to.0) * self.s,
            self.y + f64::from(to.1) * self.s,
        );
        // A rule that is neither horizontal nor vertical (the line through a
        // deleted cell) is stroked as it is.
        if (to.0 - from.0).abs() > DIAGONAL_EPSILON && (to.1 - from.1).abs() > DIAGONAL_EPSILON {
            self.ctx.set_paint(color(rgba));
            self.ctx.set_stroke(Stroke::new(w));
            self.ctx
                .stroke_path(&Line::new((x0, y0), (x1, y1)).to_path(0.1));
            return;
        }
        let horizontal = (y1 - y0).abs() < (x1 - x0).abs();
        // One thin bar at `at` across the line.
        let bar = |pen: &mut Self, offset: f64, thickness: f64, a: f64, b: f64| {
            let r = if horizontal {
                Rect::new(
                    a,
                    y0 + offset - thickness / 2.0,
                    b,
                    y0 + offset + thickness / 2.0,
                )
            } else {
                Rect::new(
                    x0 + offset - thickness / 2.0,
                    a,
                    x0 + offset + thickness / 2.0,
                    b,
                )
            };
            pen.fill(r, rgba);
        };
        let (a, b) = if horizontal {
            (x0.min(x1), x0.max(x1))
        } else {
            (y0.min(y1), y0.max(y1))
        };
        match style {
            RuleStyle::Single => bar(self, 0.0, w, a, b),
            RuleStyle::Double => {
                let t = (w / 3.0).max(1.0);
                bar(self, -t, t, a, b);
                bar(self, t, t, a, b);
            }
            RuleStyle::Dotted | RuleStyle::Dashed => {
                let (on, off) = if style == RuleStyle::Dotted {
                    (w, w * 1.5)
                } else {
                    (w * 4.0, w * 2.0)
                };
                let mut at = a;
                while at < b {
                    bar(self, 0.0, w, at, (at + on).min(b));
                    at += on + off;
                }
            }
        }
    }

    fn leader(&mut self, leader: &LeaderItem) {
        let s = self.s;
        let size = f64::from(leader.size) * s;
        let (x0, x1) = (
            self.x + f64::from(leader.x0) * s,
            self.x + f64::from(leader.x1) * s,
        );
        let baseline = self.y + f64::from(leader.baseline) * s;
        let thickness = (size * 0.07).max(1.0);
        let (pitch, mark_w, y) = match leader.kind {
            Leader::Dots => (size * 0.33, thickness, baseline - thickness),
            Leader::MiddleDots => (size * 0.33, thickness, baseline - size * 0.28),
            Leader::Hyphens => (size * 0.5, size * 0.3, baseline - size * 0.28),
            Leader::Underscore => (x1 - x0, x1 - x0, baseline + thickness),
            Leader::None => return,
        };
        if pitch <= 0.0 {
            return;
        }
        // Marks sit on a grid anchored to the right end, as Word's do, so
        // that leaders of neighbouring lines line up.
        let mut at = x1 - mark_w - pitch * 0.5;
        let rgba = leader.color;
        while at >= x0 + pitch * 0.25 {
            self.fill(Rect::new(at, y, at + mark_w, y + thickness), rgba);
            at -= pitch;
        }
        if leader.kind == Leader::Underscore {
            self.fill(Rect::new(x0, y, x1, y + thickness), rgba);
        }
    }

    fn decoration(&mut self, line: &aster_text::Decoration, ox: f32, oy: f32, s: f32) {
        use aster_text::LineKind;
        let (x0, x1) = (f64::from(ox + line.x0 * s), f64::from(ox + line.x1 * s));
        let (y, t) = (
            f64::from(oy + line.y * s),
            f64::from(line.thickness * s).max(1.0),
        );
        self.ctx.set_paint(color(line.color));
        match line.kind {
            LineKind::Solid => self.ctx.fill_rect(&Rect::new(x0, y, x1, y + t)),
            LineKind::Dotted | LineKind::Dashed => {
                let (on, off) = if line.kind == LineKind::Dotted {
                    (t, t)
                } else {
                    (t * 4.0, t * 2.0)
                };
                let mut at = x0;
                while at < x1 {
                    self.ctx
                        .fill_rect(&Rect::new(at, y, (at + on).min(x1), y + t));
                    at += on + off;
                }
            }
            LineKind::Wave => {
                let mut path = vello_cpu::kurbo::BezPath::new();
                let (step, amp) = (t * 2.0, t * 1.2);
                let mut at = x0;
                let mut up = false;
                path.move_to((at, y + t / 2.0));
                while at < x1 {
                    at = (at + step).min(x1);
                    up = !up;
                    path.line_to((at, y + t / 2.0 + if up { -amp } else { amp }));
                }
                self.ctx.set_stroke(Stroke::new(t * 0.8));
                self.ctx.stroke_path(&path);
            }
        }
    }

    /// Text that is turned a quarter about its origin
    /// ([`aster_layout::Turn`]): drawn in the paragraph's own coordinates
    /// under a turning transform. East Asian characters that stand upright
    /// ([`aster_layout::TextItem::upright`]) are turned back about the
    /// middle of their box, one by one.
    fn turned_text(&mut self, item: &aster_layout::TextItem) {
        let s = self.s as f32;
        let (ox, oy) = (
            f64::from(self.x as f32 + item.x * s),
            f64::from(self.y as f32 + item.y * s),
        );
        let clockwise = item.turn == aster_layout::Turn::Cw;
        let base = if clockwise {
            Affine::new([0.0, 1.0, -1.0, 0.0, ox, oy])
        } else {
            Affine::new([0.0, -1.0, 1.0, 0.0, ox, oy])
        };
        let paragraph: &Arc<aster_text::Paragraph> = &item.paragraph;
        let runs = if item.upright {
            paragraph.draw_runs_vertical_in(item.lines.clone())
        } else {
            paragraph.draw_runs_in(item.lines.clone())
        };
        for run in runs {
            let face = Face {
                font: &run.face.font,
                size: run.face.size * s,
                coords: &run.face.coords,
                embolden: run.face.embolden,
                skew: run.skew,
            };
            if !run.upright {
                self.buffer.clear();
                self.buffer.extend(run.glyphs.iter().map(|g| Glyph {
                    id: g.id,
                    x: g.x * s,
                    y: g.y * s,
                }));
                self.ctx.set_transform(base);
                glyphs::draw_face_scaled(
                    self.ctx,
                    self.resources,
                    &face,
                    color(run.color),
                    self.buffer,
                    run.x_scale,
                );
                continue;
            }
            let em = f64::from(face.size);
            let back = if clockwise {
                -std::f64::consts::FRAC_PI_2
            } else {
                std::f64::consts::FRAC_PI_2
            };
            for (g, advance) in run.glyphs.iter().zip(&run.advances) {
                let (cx, cy) = (
                    f64::from((g.x + advance / 2.0) * s),
                    f64::from((g.y - run.mid) * s),
                );
                // Commas and full stops stand in the top right of their
                // box: the up and right of the page, in the block's terms.
                let shift = match (run.corner, clockwise) {
                    (false, _) => (0.0, 0.0),
                    (true, true) => (-0.5 * em, -0.5 * em),
                    (true, false) => (0.5 * em, 0.5 * em),
                };
                self.ctx.set_transform(
                    base * Affine::translate(shift)
                        * Affine::translate((cx, cy))
                        * Affine::rotate(back)
                        * Affine::translate((-cx, -cy)),
                );
                self.buffer.clear();
                self.buffer.push(Glyph {
                    id: g.id,
                    x: g.x * s,
                    y: g.y * s,
                });
                glyphs::draw_face_scaled(
                    self.ctx,
                    self.resources,
                    &face,
                    color(run.color),
                    self.buffer,
                    run.x_scale,
                );
            }
        }
        self.ctx.set_transform(base);
        for line in paragraph.decorations_in(item.lines.clone(), 0.5) {
            self.decoration(&line, 0.0, 0.0, s);
        }
        self.ctx.set_transform(Affine::IDENTITY);
    }

    fn text(&mut self, item: &aster_layout::TextItem) {
        if item.turn.is_turned() {
            self.turned_text(item);
            return;
        }
        let s = self.s as f32;
        let (ox, oy) = (self.x as f32 + item.x * s, self.y as f32 + item.y * s);
        let paragraph: &Arc<aster_text::Paragraph> = &item.paragraph;
        for run in paragraph.draw_runs_in(item.lines.clone()) {
            self.buffer.clear();
            self.buffer.extend(run.glyphs.iter().map(|g| Glyph {
                id: g.id,
                x: ox + g.x * s,
                y: oy + g.y * s,
            }));
            let face = Face {
                font: &run.face.font,
                size: run.face.size * s,
                coords: &run.face.coords,
                embolden: run.face.embolden,
                skew: run.skew,
            };
            glyphs::draw_face_scaled(
                self.ctx,
                self.resources,
                &face,
                color(run.color),
                self.buffer,
                run.x_scale,
            );
        }
        for line in paragraph.decorations_in(item.lines.clone(), 0.5) {
            self.decoration(&line, ox, oy, s);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use aster_layout::Layouter;
    use aster_writer::{
        Block, Document, Drawing, DrawingContent, Inline, Paragraph, Picture, Run, RunLook,
        Section, Story,
    };

    use super::DocPainter;

    fn document() -> Document {
        let look = RunLook {
            size: 18.0,
            ..RunLook::default()
        };
        // A picture the decoders cannot read draws as a placeholder.
        let picture = Run::object(
            Inline::Drawing(Arc::new(Drawing {
                size: (40 * 12_700, 30 * 12_700),
                content: DrawingContent::Picture(Picture {
                    image: Arc::from(vec![1u8, 2, 3]),
                    crop: [0.0; 4],
                }),
                float: None,
                alt: None,
                vml: false,
            })),
            look.clone(),
        );
        let paragraph = Paragraph {
            runs: vec![Run::text("Paper and ink", look.clone()), picture],
            base: look.clone(),
            mark: look,
            ..Paragraph::default()
        };
        Document {
            body: Story {
                blocks: vec![Block::paragraph(paragraph)],
                part: None,
            },
            last_section: Arc::new(Section::default()),
            ..Document::default()
        }
    }

    #[test]
    fn a_page_is_white_paper_with_dark_text() {
        let layout = Layouter::new().layout(&document());
        let mut painter = DocPainter::new();
        let pixmap = painter.render(&layout.pages[0], 1.0);
        let data = pixmap.data();
        let (w, h) = (usize::from(pixmap.width()), usize::from(pixmap.height()));
        assert_eq!((w, h), (596, 842));
        let pixel = |x: usize, y: usize| data[y * w + x];
        let corner = pixel(2, 2);
        assert_eq!(
            (corner.r, corner.g, corner.b, corner.a),
            (255, 255, 255, 255)
        );
        // Some ink where the first line is, and the placeholder's grey box.
        let dark = (60..110)
            .flat_map(|y| (60..300).map(move |x| (x, y)))
            .filter(|(x, y)| pixel(*x, *y).r < 100)
            .count();
        assert!(dark > 50, "{dark}");
        let png = painter.encode_png(&layout.pages[0], 0.5).unwrap();
        assert_eq!(&png[1..4], b"PNG");
    }

    fn ink(bold: bool, painter: &mut DocPainter) -> usize {
        let look = RunLook {
            size: 30.0,
            bold,
            font: Some("Calibri".into()),
            east_asian_font: Some("宋体".into()),
            ..RunLook::default()
        };
        let paragraph = Paragraph {
            runs: vec![Run::text("第一章谢谢", look.clone())],
            base: look.clone(),
            mark: look,
            ..Paragraph::default()
        };
        let document = Document {
            body: Story {
                blocks: vec![Block::paragraph(paragraph)],
                part: None,
            },
            last_section: Arc::new(Section::default()),
            ..Document::default()
        };
        let layout = Layouter::new().layout(&document);
        let pixmap = painter.render(&layout.pages[0], 2.0);
        pixmap.data().iter().filter(|p| p.r < 128).count()
    }

    #[test]
    fn bold_east_asian_text_has_more_ink_even_after_regular_text() {
        let mut painter = DocPainter::new();
        let regular = ink(false, &mut painter);
        let bold = ink(true, &mut painter);
        assert!(bold * 100 > regular * 118, "{regular} {bold}");
    }

    /// A PNG two pixels wide: the left one red, the right one blue.
    fn red_and_blue() -> Vec<u8> {
        let mut bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut bytes, 32, 1);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            let mut data = Vec::new();
            for x in 0..32 {
                data.extend_from_slice(if x < 16 { &[255, 0, 0] } else { &[0, 0, 255] });
            }
            writer.write_image_data(&data).unwrap();
        }
        bytes
    }

    /// The colour at the middle of the picture, and just inside its left
    /// edge, of a page that holds `red_and_blue` cropped by `crop`.
    fn picture_colours(crop: [f64; 4]) -> ([u8; 3], [u8; 3]) {
        let look = RunLook {
            size: 12.0,
            ..RunLook::default()
        };
        let picture = Run::object(
            Inline::Drawing(Arc::new(Drawing {
                size: (80 * 12_700, 40 * 12_700),
                content: DrawingContent::Picture(Picture {
                    image: Arc::from(red_and_blue()),
                    crop,
                }),
                float: None,
                alt: None,
                vml: false,
            })),
            look.clone(),
        );
        let paragraph = Paragraph {
            runs: vec![picture],
            base: look.clone(),
            mark: look,
            ..Paragraph::default()
        };
        let document = Document {
            body: Story {
                blocks: vec![Block::paragraph(paragraph)],
                part: None,
            },
            last_section: Arc::new(Section::default()),
            ..Document::default()
        };
        let layout = Layouter::new().layout(&document);
        let rect = layout.pages[0]
            .items
            .iter()
            .find_map(|item| match item {
                aster_layout::Item::Picture(p) => Some(p.rect),
                _ => None,
            })
            .expect("a picture");
        let mut painter = DocPainter::new();
        let pixmap = painter.render(&layout.pages[0], 1.0);
        let w = usize::from(pixmap.width());
        let at = |x: f32, y: f32| {
            let p = pixmap.data()[y as usize * w + x as usize];
            [p.r, p.g, p.b]
        };
        let y = (rect.y0 + rect.y1) / 2.0;
        (at((rect.x0 + rect.x1) / 2.0, y), at(rect.x0 + 3.0, y))
    }

    #[test]
    fn a_cropped_picture_shows_only_the_part_that_is_left() {
        let (_, left) = picture_colours([0.0; 4]);
        // The whole picture: red on the left half, blue on the right.
        assert!(left[0] > 200 && left[2] < 60, "{left:?}");
        // Half of the width cropped off the left: all of what is shown is
        // the blue pixel.
        let (middle, left) = picture_colours([0.5, 0.0, 0.0, 0.0]);
        assert!(middle[2] > 200 && middle[0] < 60, "{middle:?}");
        assert!(left[2] > 200 && left[0] < 60, "{left:?}");
        // And the right half cropped off: all red.
        let (middle, left) = picture_colours([0.0, 0.0, 0.5, 0.0]);
        assert!(middle[0] > 200 && middle[2] < 60, "{middle:?}");
        assert!(left[0] > 200 && left[2] < 60, "{left:?}");
    }

    fn page_of(graphic: aster_writer::Graphic, size: (i64, i64)) -> aster_layout::Page {
        let look = RunLook {
            size: 12.0,
            ..RunLook::default()
        };
        let object = Run::object(
            Inline::Drawing(Arc::new(Drawing {
                size,
                content: DrawingContent::Graphic(graphic),
                float: None,
                alt: None,
                vml: false,
            })),
            look.clone(),
        );
        let paragraph = Paragraph {
            runs: vec![object],
            base: look.clone(),
            mark: look,
            ..Paragraph::default()
        };
        let document = Document {
            body: Story {
                blocks: vec![Block::paragraph(paragraph)],
                part: None,
            },
            last_section: Arc::new(Section::default()),
            ..Document::default()
        };
        Layouter::new().layout(&document).pages[0].clone()
    }

    #[test]
    fn a_shape_is_painted_in_its_colour_and_a_dashed_line_has_gaps() {
        use aster_shapes::Dash;
        use aster_writer::graphic::{BoxShape, Geometry, Outline, ShapeLook, Xform};
        let shape = |dash| {
            aster_writer::Graphic::Shape(Arc::new(BoxShape {
                look: ShapeLook {
                    geometry: Geometry::Preset {
                        name: "ellipse".into(),
                        adjust: vec![],
                    },
                    fill: Some([200, 20, 20, 255]),
                    line: Some(Outline {
                        width: 4.0,
                        color: [0, 0, 200, 255],
                        dash,
                        head: None,
                        tail: None,
                    }),
                },
                xform: Xform::default(),
                fill_other: false,
                text_color: None,
            }))
        };
        let page = page_of(shape(Dash::Solid), (100 * 12_700, 60 * 12_700));
        let bounds = page
            .items
            .iter()
            .find_map(|i| match i {
                aster_layout::Item::Shape(s) => Some(s.bounds),
                _ => None,
            })
            .expect("a shape");
        let pixmap = DocPainter::new().render(&page, 1.0);
        let w = usize::from(pixmap.width());
        let at = |x: f32, y: f32| {
            let p = pixmap.data()[y as usize * w + x as usize];
            [p.r, p.g, p.b]
        };
        let (cx, cy) = ((bounds.x0 + bounds.x1) / 2.0, (bounds.y0 + bounds.y1) / 2.0);
        assert_eq!(at(cx, cy), [200, 20, 20]);
        // The corner of the frame is outside an ellipse: paper.
        assert_eq!(at(bounds.x0 + 3.0, bounds.y0 + 3.0), [255, 255, 255]);
        // The outline at the top of the ellipse is blue where it is
        // solid; a dashed one has paper in it somewhere.
        let blue = |page: &aster_layout::Page| {
            let pixmap = DocPainter::new().render(page, 1.0);
            let y = (bounds.y0 + 2.0) as usize;
            (0..usize::from(pixmap.width()))
                .filter(|x| {
                    let p = pixmap.data()[y * usize::from(pixmap.width()) + x];
                    p.b > 150 && p.r < 80
                })
                .count()
        };
        let solid = blue(&page);
        let dashed = blue(&page_of(shape(Dash::Dash), (100 * 12_700, 60 * 12_700)));
        assert!(solid > 20, "{solid}");
        assert!(dashed < solid, "{dashed} {solid}");
    }

    #[test]
    fn a_chart_is_painted_from_its_saved_values() {
        let chart = aster_ooxml::chart::read_chart(
            br#"<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart><c:plotArea><c:barChart><c:barDir val="col"/><c:grouping val="clustered"/><c:ser><c:idx val="0"/><c:order val="0"/><c:val><c:numRef><c:f>Sheet1!$B$2:$B$3</c:f><c:numCache><c:ptCount val="2"/><c:pt idx="0"><c:v>3</c:v></c:pt><c:pt idx="1"><c:v>5</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser><c:axId val="1"/><c:axId val="2"/></c:barChart><c:catAx><c:axId val="1"/><c:crossAx val="2"/></c:catAx><c:valAx><c:axId val="2"/><c:crossAx val="1"/></c:valAx></c:plotArea></c:chart></c:chartSpace>"#,
            "chart1.xml",
            &aster_ooxml::drawingml::Theme::default(),
        );
        let page = page_of(
            aster_writer::Graphic::Chart(Arc::new(chart)),
            (200 * 12_700, 120 * 12_700),
        );
        assert!(
            page.items
                .iter()
                .any(|i| matches!(i, aster_layout::Item::Chart(_)))
        );
        let mut painter = DocPainter::new();
        let pixmap = painter.render(&page, 1.0);
        // The first series is the theme's first accent colour.
        let blue = pixmap
            .data()
            .iter()
            .filter(|p| p.b > 150 && p.r < 120 && p.g > 80 && p.g < 160)
            .count();
        assert!(blue > 500, "{blue}");
        // Again from the cache gives the same pixels.
        let again = painter.render(&page, 1.0);
        assert!(pixmap.data() == again.data());
    }
}
