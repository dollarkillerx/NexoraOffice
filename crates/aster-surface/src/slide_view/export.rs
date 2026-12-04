//! A presentation drawn for export: as pictures (the slide at a pixel width,
//! drawn as the window draws it) and onto the pages of a PDF.
//!
//! The PDF page is the slide drawn a second time, from the same laid-out
//! shapes and text as the screen, into krilla instead of the pixel
//! renderer, one point to a point of the slide (EMU / 12 700):
//!
//! - text is text: every line of every paragraph is written as glyphs of the
//!   fonts it was laid out in (subsets embedded, a ToUnicode map), with its
//!   underlines, strikethroughs and highlights, turned with its shape;
//! - shapes, outlines, dashes, arrowheads, table cell fills and grid lines
//!   are paths; solid fills, linear gradients and radial (`circle`) gradients
//!   are real PDF paint;
//! - pictures are images (a JPEG as it is, anything else decoded), cropped
//!   and cut to their shape by a clip; a picture fill that is stretched is a
//!   picture too;
//! - what the PDF cannot say is drawn by the screen's own code into a
//!   picture of that element alone, at the export's resolution (192 dpi
//!   unless asked), and put in its place: shadows (with their blur), the
//!   rectangular and `shape` path gradients (drawn as rings), tiled picture
//!   fills, and charts (the chart code only draws pixels);
//! - links on text and shapes are link annotations (see [`PdfLink`]).
//!
//! Nothing of the show is drawn: no animation state, no prompts, no
//! selection, as thumbnails are.

use std::collections::HashMap;
use std::sync::Arc;

use aster_slides::{
    EMU_PER_POINT, Fill, Gradient, GradientPath, Link, LinkKind, Outline, PictureMode, Role, Shape,
};
use aster_text::Paragraph;
use krilla::Data;
use krilla::color::rgb;
use krilla::geom::{Size, Transform};
use krilla::image::Image;
use krilla::num::NormalizedF32;
use krilla::paint::{
    Fill as PdfFill, FillRule as PdfRule, LinearGradient, Paint, RadialGradient, SpreadMethod,
    Stop, StrokeDash,
};
use krilla::surface::Surface;
use vello_cpu::kurbo::{Affine, BezPath, Rect, Shape as _};
use vello_cpu::{Pixmap, RenderContext};

use super::export_turned::pdf_body_paragraph;
use super::fills::{FillAt, sample};
use super::{LaidCell, LaidShape, PAGE, PAGE_BOX, PAGE_LINE, SlideView, shape_transform, shapes};
use crate::pdf_common::{Fonts, clusters, draw_runs, fill, image, path, stroke};
use crate::text_surface::Rgba8;

/// The most pixels on a side of a picture made of one element.
const MAX_RASTER_SIDE: f64 = 4_096.0;
/// Pictures that are not JPEG are shrunk to this many pixels on the longer
/// side before they are stored.
const MAX_PICTURE_SIDE: u32 = 3_072;
/// Pixels to the point a chart is drawn in (216 dpi).
const CHART_PIXELS_PER_POINT: f64 = 3.0;
/// Units of the page's drawing to the point. The slide is laid out and
/// drawn at this many units to the point (and scaled down by it in the
/// page), because the text layout snaps glyph positions to whole units: at
/// one unit to the point lines would come out up to a few percent wider.
pub(crate) const UNITS: f64 = 8.0;
/// The thinnest line, in units.
const HAIRLINE: f64 = 0.25 * UNITS;
/// The largest page, in points (the PDF limit, 200 inches).
const MAX_PAGE_POINTS: f64 = 14_400.0;
/// The widest picture of a slide, in pixels.
pub(crate) const MAX_PICTURE_WIDTH: u32 = 8_192;

/// Where a link on a slide goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PdfTarget {
    Url(String),
    /// A slide of the presentation, by its id.
    SlideId(u64),
    Next,
    Previous,
    First,
    Last,
}

/// A linked area of a page: points from the page's top-left, and where it
/// goes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PdfLink {
    pub rect: [f64; 4],
    pub target: PdfTarget,
}

/// What the pages of one PDF share: the fonts and the pictures, each
/// embedded once.
#[derive(Default)]
pub(crate) struct PdfState {
    pub fonts: Fonts,
    images: HashMap<usize, Option<Image>>,
    /// Pictures with their colours adjusted, as images of their own.
    adjusted: HashMap<(usize, crate::picture_adjust::LookKey), Option<Image>>,
}

impl PdfState {
    /// A picture's bytes as an image: a JPEG as it is, anything else decoded;
    /// `None` for what cannot be shown.
    fn image_of(&mut self, bytes: &Arc<[u8]>) -> Option<Image> {
        let key = bytes.as_ptr() as usize;
        if let Some(found) = self.images.get(&key) {
            return found.clone();
        }
        let made = make_image(bytes);
        self.images.insert(key, made.clone());
        made
    }
}

impl PdfState {
    /// A picture whose look says its colours are changed: decoded, worked
    /// on and embedded as plain pixels (a JPEG loses its own compression
    /// then: the page is larger by what the pixels take, which the PDF's
    /// own deflate makes smaller again). A plain look is [`Self::image_of`].
    fn adjusted_image_of(
        &mut self,
        bytes: &Arc<[u8]>,
        look: &aster_slides::PictureLook,
    ) -> Option<Image> {
        if look.is_plain() {
            return self.image_of(bytes);
        }
        let key = (bytes.as_ptr() as usize, crate::picture_adjust::key(look));
        if let Some(found) = self.adjusted.get(&key) {
            return found.clone();
        }
        let made = aster_image::decode(bytes, MAX_PICTURE_SIDE)
            .ok()
            .map(|mut decoded| {
                crate::picture_adjust::apply(&mut decoded.pixels, look);
                Image::from_rgba8(decoded.pixels, decoded.width, decoded.height)
            });
        self.adjusted.insert(key, made.clone());
        made
    }
}

fn make_image(bytes: &Arc<[u8]>) -> Option<Image> {
    if aster_image::sniff(bytes) == aster_image::Kind::Jpeg {
        let data: Arc<dyn AsRef<[u8]> + Send + Sync> = Arc::new(bytes.clone());
        if let Ok(image) = Image::from_jpeg(Data::from(data), true) {
            return Some(image);
        }
    }
    let decoded = aster_image::decode(bytes, MAX_PICTURE_SIDE).ok()?;
    Some(Image::from_rgba8(
        decoded.pixels,
        decoded.width,
        decoded.height,
    ))
}

fn kt(transform: Affine) -> Transform {
    let c = transform.as_coeffs();
    Transform::from_row(
        c[0] as f32,
        c[1] as f32,
        c[2] as f32,
        c[3] as f32,
        c[4] as f32,
        c[5] as f32,
    )
}

/// An affine map of a rectangle's corners as the rectangle that holds them.
pub(super) fn bounds_of(transform: Affine, rect: Rect) -> Rect {
    (transform * rect.to_path(0.1)).bounding_box()
}

/// The stroke of an outline `px` points wide.
fn pdf_stroke_of(line: &Outline, px: f64) -> krilla::paint::Stroke {
    use aster_shapes::{LineCap, LineJoin};
    let mut pen = stroke(line.color, px);
    pen.line_cap = match line.cap {
        LineCap::Flat => krilla::paint::LineCap::Butt,
        LineCap::Round => krilla::paint::LineCap::Round,
        LineCap::Square => krilla::paint::LineCap::Square,
    };
    pen.line_join = match line.join {
        LineJoin::Round => krilla::paint::LineJoin::Round,
        LineJoin::Bevel => krilla::paint::LineJoin::Bevel,
        LineJoin::Miter => krilla::paint::LineJoin::Miter,
    };
    pen.miter_limit = 4.0;
    let pattern = line.dash.pattern();
    let array: Vec<f32> = pattern.iter().map(|p| (p * px) as f32).collect();
    if !array.is_empty() && array.iter().all(|v| v.is_finite() && *v > 0.0) {
        pen.dash = Some(StrokeDash { array, offset: 0.0 });
    }
    pen
}

/// Write the lines of a laid-out paragraph whose top left corner is at
/// `(x, y)`: highlights, then each line's glyphs as text, then underlines
/// and strikethroughs.
pub(crate) fn pdf_paragraph(
    surface: &mut Surface<'_>,
    fonts: &mut Fonts,
    paragraph: &Paragraph,
    x: f64,
    y: f64,
) {
    pdf_shades(surface, paragraph, x, y);
    let ranges = paragraph.line_ranges();
    for (index, line) in paragraph.lines().iter().enumerate() {
        pdf_line(
            surface,
            fonts,
            paragraph,
            index,
            line.top,
            line.height,
            ranges.get(index),
            x,
            y,
        );
    }
    pdf_decorations(surface, paragraph, x, y);
}

/// The highlights behind a paragraph whose top left corner is at `(x, y)`.
pub(super) fn pdf_shades(surface: &mut Surface<'_>, paragraph: &Paragraph, x: f64, y: f64) {
    for ([x0, y0, x1, y1], rgba) in paragraph.shades(f32::MIN, f32::MAX) {
        let rect = Rect::new(
            x + f64::from(x0),
            y + f64::from(y0),
            x + f64::from(x1),
            y + f64::from(y1),
        );
        if let Some(shape) = path(&rect) {
            surface.set_fill(Some(fill(rgba)));
            surface.set_stroke(None);
            surface.draw_path(&shape);
        }
    }
}

/// The underlines and strikethroughs of a paragraph whose top left corner is
/// at `(x, y)`.
pub(super) fn pdf_decorations(surface: &mut Surface<'_>, paragraph: &Paragraph, x: f64, y: f64) {
    for decoration in paragraph.decorations(f32::MIN, f32::MAX, (0.25 * UNITS) as f32) {
        pdf_decoration(surface, &decoration, x, y);
    }
}

/// One line of a paragraph as text.
#[allow(clippy::too_many_arguments)]
pub(crate) fn pdf_line(
    surface: &mut Surface<'_>,
    fonts: &mut Fonts,
    paragraph: &Paragraph,
    index: usize,
    top: f32,
    height: f32,
    range: Option<&std::ops::Range<usize>>,
    x: f64,
    y: f64,
) {
    let middle = top + height / 2.0;
    let runs = paragraph.draw_runs_in(index..index + 1);
    if runs.is_empty() {
        return;
    }
    let range = range.cloned().unwrap_or(0..0);
    let clusters = clusters(paragraph, &runs, middle, range);
    draw_runs(surface, fonts, paragraph.text(), &runs, &clusters, x, y);
}

fn pdf_decoration(surface: &mut Surface<'_>, line: &aster_text::Decoration, x: f64, y: f64) {
    use aster_text::LineKind;
    let (x0, x1) = (x + f64::from(line.x0), x + f64::from(line.x1));
    let top = y + f64::from(line.y);
    let t = f64::from(line.thickness).max(0.25 * UNITS);
    surface.set_stroke(None);
    match line.kind {
        LineKind::Solid => {
            if let Some(shape) = path(&Rect::new(x0, top, x1, top + t)) {
                surface.set_fill(Some(fill(line.color)));
                surface.draw_path(&shape);
            }
        }
        LineKind::Dotted | LineKind::Dashed => {
            let (on, off) = if line.kind == LineKind::Dotted {
                (t, t)
            } else {
                (t * 4.0, t * 2.0)
            };
            let mut at = x0;
            let mut count = 0;
            while at < x1 && count < 4_000 {
                if let Some(shape) = path(&Rect::new(at, top, (at + on).min(x1), top + t)) {
                    surface.set_fill(Some(fill(line.color)));
                    surface.draw_path(&shape);
                }
                at += on + off;
                count += 1;
            }
        }
        LineKind::Wave => {
            let mut wave = BezPath::new();
            let (step, amp) = (t * 2.0, t * 1.2);
            let mut at = x0;
            let mut up = false;
            wave.move_to((at, top + t / 2.0));
            let mut count = 0;
            while at < x1 && count < 4_000 {
                at = (at + step).min(x1);
                up = !up;
                wave.line_to((at, top + t / 2.0 + if up { -amp } else { amp }));
                count += 1;
            }
            if let Some(shape) = path(&wave) {
                surface.set_fill(None);
                surface.set_stroke(Some(stroke(line.color, t)));
                surface.draw_path(&shape);
                surface.set_stroke(None);
            }
        }
    }
}

/// The most characters of speaker notes put on pages, and the most pages
/// of them for one slide.
const MAX_NOTES_CHARS: usize = 200_000;
const MAX_NOTES_PAGES: usize = 200;

/// Speaker notes laid out for pages (see [`SlideView::notes_pages`]).
pub(crate) struct NotesPages {
    paragraphs: Vec<Paragraph>,
    /// Per page: paragraph, line and the line's top in points.
    pages: Vec<Vec<(usize, usize, f64)>>,
    margin: f64,
}

impl NotesPages {
    /// How many pages the notes take; 0 when there are none.
    pub(crate) fn count(&self) -> usize {
        if self.paragraphs.is_empty() {
            0
        } else {
            self.pages.len()
        }
    }
}

/// An element drawn as pixels: the map from page points to its pixels, and
/// the page's own rectangle it covers.
struct Raster {
    map: Affine,
    zoom: f64,
}

impl Raster {
    fn rect(&self, rect: Rect) -> Rect {
        Rect::from_points(
            self.map * rect.origin(),
            self.map * vello_cpu::kurbo::Point::new(rect.x1, rect.y1),
        )
    }

    fn path(&self, path: &BezPath) -> BezPath {
        let mut mapped = path.clone();
        mapped.apply_affine(self.map);
        mapped
    }

    /// A transform about the page's points, as one about the picture's.
    fn transform(&self, transform: Affine) -> Affine {
        self.map * transform * self.map.inverse()
    }
}

impl SlideView {
    /// Forget the laid-out slides: for an export that goes through the
    /// slides once.
    pub(crate) fn forget_laid(&mut self) {
        self.laid.clear();
    }

    /// The page's size in points.
    pub(crate) fn page_points(&self) -> (f64, f64) {
        let (w, h) = self.presentation.size;
        (
            (w as f64 / EMU_PER_POINT).clamp(1.0, MAX_PAGE_POINTS),
            (h as f64 / EMU_PER_POINT).clamp(1.0, MAX_PAGE_POINTS),
        )
    }

    /// Slide `index` drawn `width` pixels wide as the window draws it (the
    /// height from the slide's proportions, both clamped), without
    /// prompts, selection or show effects.
    pub(crate) fn render_pixmap(&mut self, index: usize, width: u32) -> Result<Pixmap, String> {
        if index >= self.count() {
            return Err("no such slide".to_owned());
        }
        let (w, h) = crate::slide_export::picture_size(&self.presentation, width);
        let (w, h) = (f64::from(w), f64::from(h));
        self.exporting = true;
        self.resize(w as u16, h as u16, 1.0);
        self.drawn = None;
        self.ctx.reset();
        self.ctx.set_fill_rule(vello_cpu::peniko::Fill::NonZero);
        self.ctx.set_transform(Affine::IDENTITY);
        self.ctx.set_paint(super::color(PAGE));
        let page = Rect::new(0.0, 0.0, w, h);
        self.ctx.fill_rect(&page);
        self.draw_slide(index, page, true);
        self.ctx.flush();
        self.ctx.render(&mut self.pixmap, &mut self.resources);
        // The laid-out slide is for this width only.
        self.laid.clear();
        Ok(self.pixmap.clone())
    }

    /// Draw `paint` into a picture of `area` (page points) at `zoom` pixels
    /// to the point, and put it on the page. `paint` draws with the
    /// renderer, in the picture's pixels (see [`Raster`]).
    fn raster(
        &mut self,
        surface: &mut Surface<'_>,
        area: Rect,
        zoom: f64,
        paint: impl FnOnce(&mut SlideView, &Raster),
    ) {
        let (pw, ph) = self.page_points();
        let area = area.intersect(Rect::new(0.0, 0.0, pw * UNITS, ph * UNITS));
        if !(area.width() > 0.01 && area.height() > 0.01) {
            return;
        }
        let mut zoom = zoom.max(0.01);
        let side = area.width().max(area.height());
        if side * zoom > MAX_RASTER_SIDE {
            zoom = MAX_RASTER_SIDE / side;
        }
        let (w, h) = (
            (area.width() * zoom).ceil().max(1.0),
            (area.height() * zoom).ceil().max(1.0),
        );
        let raster = Raster {
            map: Affine::scale(zoom) * Affine::translate((-area.x0, -area.y0)),
            zoom,
        };
        let mut scratch = RenderContext::new(w as u16, h as u16);
        std::mem::swap(&mut self.ctx, &mut scratch);
        self.ctx.reset();
        self.ctx.set_fill_rule(vello_cpu::peniko::Fill::NonZero);
        self.ctx.set_transform(Affine::IDENTITY);
        paint(self, &raster);
        self.ctx.set_transform(Affine::IDENTITY);
        self.ctx.flush();
        let mut pixmap = Pixmap::new(w as u16, h as u16);
        self.ctx.render(&mut pixmap, &mut self.resources);
        std::mem::swap(&mut self.ctx, &mut scratch);
        let picture = image(&pixmap);
        if let Some(size) = Size::from_wh((w / zoom) as f32, (h / zoom) as f32) {
            surface.push_transform(&Transform::from_translate(area.x0 as f32, area.y0 as f32));
            surface.draw_image(picture, size);
            surface.pop();
        }
    }

    /// The speaker notes laid out for pages of `page_points()` points: one
    /// paragraph per line of the notes, wrapped, cut into pages by lines.
    pub(crate) fn notes_pages(&mut self, text: &str) -> NotesPages {
        let (pw, ph) = self.page_points();
        let side = pw.min(ph);
        let margin = (side * 0.07).clamp(12.0, 60.0) * UNITS;
        let size = (side / 540.0 * 14.0).clamp(7.0, 30.0) * UNITS;
        let (pw, ph) = (pw * UNITS, ph * UNITS);
        let width = (pw - 2.0 * margin).max(10.0 * UNITS) as f32;
        let text: String = text.chars().take(MAX_NOTES_CHARS).collect();
        let mut paragraphs = Vec::new();
        for line in text.lines() {
            let language =
                aster_text::segment::guess_language(line, crate::text_surface::DEFAULT_LANGUAGE);
            paragraphs.push(self.shaper.lay_out(&aster_text::Spec {
                text: line,
                base: super::style(size as f32, false, false, false),
                spans: &[],
                language,
                width: Some(width),
                scale: 1.0,
                line_height: super::LINE_HEIGHT,
                align: aster_text::Align::Start,
                rules: aster_text::Rules::for_language(language),
            }));
        }
        let bottom = ph - margin;
        let gap = size * 0.5;
        let mut pages: Vec<Vec<(usize, usize, f64)>> = vec![Vec::new()];
        let mut y = margin;
        for (index, paragraph) in paragraphs.iter().enumerate() {
            for (n, line) in paragraph.lines().iter().enumerate() {
                let height = f64::from(line.height);
                let page_empty = pages.last().is_some_and(Vec::is_empty);
                if y + height > bottom && !page_empty && pages.len() < MAX_NOTES_PAGES {
                    pages.push(Vec::new());
                    y = margin;
                }
                if let Some(page) = pages.last_mut() {
                    page.push((index, n, y));
                }
                y += height;
            }
            y += gap;
        }
        NotesPages {
            paragraphs,
            pages,
            margin,
        }
    }

    /// Page `n` of the notes (see [`SlideView::notes_pages`]).
    pub(crate) fn pdf_notes_page(
        &mut self,
        notes: &NotesPages,
        n: usize,
        state: &mut PdfState,
        surface: &mut Surface<'_>,
    ) {
        let Some(page) = notes.pages.get(n) else {
            return;
        };
        surface.push_transform(&Transform::from_scale(
            (1.0 / UNITS) as f32,
            (1.0 / UNITS) as f32,
        ));
        for (index, line, y) in page {
            let Some(paragraph) = notes.paragraphs.get(*index) else {
                continue;
            };
            let Some(line_box) = paragraph.lines().get(*line) else {
                continue;
            };
            let ranges = paragraph.line_ranges();
            pdf_line(
                surface,
                &mut state.fonts,
                paragraph,
                *line,
                line_box.top,
                line_box.height,
                ranges.get(*line),
                notes.margin,
                y - f64::from(line_box.top),
            );
        }
        surface.pop();
    }

    /// Slide `index` as a PDF page of `page_points()` points; `dpi` is the
    /// resolution of the pieces that are pictures. Returns the links on it.
    pub(crate) fn pdf_page(
        &mut self,
        index: usize,
        state: &mut PdfState,
        surface: &mut Surface<'_>,
        dpi: f64,
    ) -> Vec<PdfLink> {
        // Pixels to a unit of the pieces that are pictures.
        let zoom = (dpi / 72.0).clamp(1.0, 8.0) / UNITS;
        let (pw, ph) = self.page_points();
        let page = Rect::new(0.0, 0.0, pw * UNITS, ph * UNITS);
        let px_per_emu = UNITS / EMU_PER_POINT;
        let laid = self.laid_slide(index, page);
        let presentation = self.presentation.clone();
        let slide = &presentation.slides[index];
        let mut links: Vec<PdfLink> = Vec::new();
        surface.push_transform(&Transform::from_scale(
            (1.0 / UNITS) as f32,
            (1.0 / UNITS) as f32,
        ));
        if let Some(shape) = path(&page) {
            surface.set_fill(Some(fill(PAGE)));
            surface.set_stroke(None);
            surface.draw_path(&shape);
        }
        if let Some(background) = &slide.background {
            self.pdf_fill_area(
                surface,
                state,
                background,
                &page.to_path(0.1),
                page,
                Affine::IDENTITY,
                0.0,
                px_per_emu,
                zoom,
            );
        }
        for laid_shape in laid.shapes.iter() {
            let shape = &slide.shapes[laid_shape.index];
            let frame = Rect::new(
                shape.frame.x as f64 * px_per_emu,
                shape.frame.y as f64 * px_per_emu,
                (shape.frame.x + shape.frame.width) as f64 * px_per_emu,
                (shape.frame.y + shape.frame.height) as f64 * px_per_emu,
            );
            if !laid_shape.visible {
                // Nothing to draw, but a click on it may still go somewhere.
                if !shape.inherited
                    && let Some(target) = shape.link.as_ref().and_then(target_of)
                {
                    push_link(
                        &mut links,
                        bounds_of(shape_transform(shape, frame), frame),
                        &target,
                        page,
                    );
                }
                continue;
            }
            self.pdf_shape(
                surface, state, shape, laid_shape, frame, page, px_per_emu, zoom, &mut links,
            );
        }
        surface.pop();
        links
    }

    #[allow(clippy::too_many_arguments)]
    fn pdf_shape(
        &mut self,
        surface: &mut Surface<'_>,
        state: &mut PdfState,
        shape: &Shape,
        laid_shape: &LaidShape,
        frame: Rect,
        page: Rect,
        px_per_emu: f64,
        zoom: f64,
        links: &mut Vec<PdfLink>,
    ) {
        let transform = shape_transform(shape, frame);
        let parts = shapes::shape_parts(shape, frame);
        self.pdf_shadow(surface, shape, &parts, frame, transform, px_per_emu, zoom);
        if let Some(shape_fill) = &shape.fill
            && !shape.geometry.is_line()
        {
            for part in parts.iter().filter(|part| part.fill) {
                self.pdf_fill_area(
                    surface,
                    state,
                    shape_fill,
                    &part.path,
                    frame,
                    transform,
                    shape.rotation,
                    px_per_emu,
                    zoom,
                );
            }
        }
        let mut boxed = laid_shape.label.is_some() && shape.role != Role::Picture;
        if let Some(chart) = &shape.chart {
            let pixels = self.charts.pixmap(
                chart,
                frame.width() / UNITS * CHART_PIXELS_PER_POINT,
                frame.height() / UNITS * CHART_PIXELS_PER_POINT,
                CHART_PIXELS_PER_POINT,
            );
            if let Some(size) = Size::from_wh(frame.width() as f32, frame.height() as f32) {
                surface.push_transform(&kt(transform));
                surface
                    .push_transform(&Transform::from_translate(frame.x0 as f32, frame.y0 as f32));
                surface.draw_image(image(&pixels), size);
                surface.pop();
                surface.pop();
            }
            boxed = false;
        }
        if let Some(picture) = &shape.picture {
            match state.adjusted_image_of(&picture.image, &picture.look) {
                Some(found) => {
                    // A picture in a shape that is not a rectangle is cut to
                    // it.
                    let clip = shape.geometry != aster_slides::Geometry::Rect && !parts.is_empty();
                    surface.push_transform(&kt(transform));
                    let mut pushed = false;
                    if clip && let Some(outline) = path(&parts[0].path) {
                        surface.push_clip_path(&outline, &PdfRule::NonZero);
                        pushed = true;
                    }
                    pdf_picture(surface, found, frame, picture.crop, 1.0);
                    if pushed {
                        surface.pop();
                    }
                    surface.pop();
                }
                None => boxed = true,
            }
        } else if shape.role == Role::Picture {
            boxed = true;
        }
        if boxed && let Some(label) = &laid_shape.label {
            surface.push_transform(&kt(transform));
            if let Some(outline) = path(&frame) {
                surface.set_fill(Some(fill(PAGE_BOX)));
                surface.set_stroke(None);
                surface.draw_path(&outline);
                surface.set_fill(None);
                surface.set_stroke(Some(stroke(PAGE_LINE, 0.5 * UNITS)));
                surface.draw_path(&outline);
                surface.set_stroke(None);
            }
            let fits = f64::from(label.width()) <= frame.width() * 0.9
                && f64::from(label.height()) <= frame.height() * 0.9;
            if fits {
                let x = (frame.x0 + frame.x1 - f64::from(label.width())) / 2.0;
                let y = (frame.y0 + frame.y1 - f64::from(label.height())) / 2.0;
                pdf_paragraph(surface, &mut state.fonts, label, x, y);
            }
            surface.pop();
        }
        if !laid_shape.cells.is_empty() {
            let lines = match (&shape.table, &laid_shape.grid) {
                (Some(table), Some(grid)) => Some((table, grid)),
                _ => None,
            };
            self.pdf_table(
                surface,
                state,
                shape,
                &laid_shape.cells,
                lines,
                frame,
                transform,
                px_per_emu,
                zoom,
            );
            self.pdf_cell_links(
                shape,
                &laid_shape.cells,
                frame,
                transform,
                px_per_emu,
                page,
                links,
            );
        }
        if let Some(line) = shape.line {
            let px = (line.width as f64 * px_per_emu).max(HAIRLINE);
            surface.push_transform(&kt(transform));
            surface.set_fill(None);
            for part in parts.iter().filter(|part| part.stroke) {
                if let Some(outline) = path(&shapes::stroke_path(part, &line, px)) {
                    surface.set_stroke(Some(pdf_stroke_of(&line, px)));
                    surface.draw_path(&outline);
                }
            }
            surface.set_stroke(None);
            for part in parts.iter().filter(|part| part.stroke) {
                let Some(((start, head), (end, tail))) = part.ends else {
                    continue;
                };
                for (point, direction, arrow) in [(start, head, line.head), (end, tail, line.tail)]
                {
                    if let Some(arrow) = arrow
                        && let Some(outline) = path(&shapes::head_path(point, direction, px, arrow))
                    {
                        surface.set_fill(Some(fill(line.color)));
                        surface.draw_path(&outline);
                    }
                }
            }
            surface.pop();
        }
        // Text turns with the shape but is not mirrored by a flip.
        let text_transform = shapes::text_transform(shape, frame);
        surface.push_transform(&kt(text_transform));
        let direction = shape
            .text
            .as_ref()
            .map_or(aster_slides::TextDirection::Horizontal, |b| b.direction);
        for (x, y, paragraph) in &laid_shape.texts {
            pdf_body_paragraph(
                surface,
                &mut state.fonts,
                paragraph,
                frame.x0 + x,
                frame.y0 + y,
                direction,
            );
        }
        surface.pop();
        // Links: on the text, then on the shape.
        if let Some(body) = &shape.text {
            for para in laid_shape.paras.iter() {
                let (Some(paragraph), Some(source)) = (&para.laid, body.paragraphs.get(para.index))
                else {
                    continue;
                };
                let mut start = 0;
                for run in &source.runs {
                    let end = start + run.text.len();
                    if let Some(link) = &run.link
                        && let Some(target) = target_of(link)
                    {
                        for r in paragraph.rects(start..end) {
                            let local = Rect::new(
                                frame.x0 + para.x + f64::from(r[0]),
                                frame.y0 + para.y + f64::from(r[1]),
                                frame.x0 + para.x + f64::from(r[2]),
                                frame.y0 + para.y + f64::from(r[3]),
                            );
                            push_link(links, bounds_of(text_transform, local), &target, page);
                        }
                    }
                    start = end;
                }
            }
        }
        if let Some(link) = &shape.link
            && let Some(target) = target_of(link)
        {
            push_link(links, bounds_of(transform, frame), &target, page);
        }
    }

    /// The shadow of a shape, as a picture of itself.
    #[allow(clippy::too_many_arguments)]
    fn pdf_shadow(
        &mut self,
        surface: &mut Surface<'_>,
        shape: &Shape,
        parts: &[shapes::Part],
        frame: Rect,
        transform: Affine,
        px_per_emu: f64,
        zoom: f64,
    ) {
        let Some(shadow) = shape.shadow else {
            return;
        };
        if shadow.color[3] == 0 || parts.is_empty() {
            return;
        }
        let reach = (shadow.distance as f64 * px_per_emu).abs().min(4_000.0)
            + (shadow.blur as f64 * px_per_emu).clamp(0.0, 400.0) * 1.5
            + shape
                .line
                .map_or(0.0, |line| line.width as f64 * px_per_emu)
            + 2.0;
        let area = bounds_of(transform, frame).inflate(reach, reach);
        self.raster(surface, area, zoom, |view, raster| {
            let frame = raster.rect(frame);
            let parts = shapes::shape_parts(shape, frame);
            let transform = shape_transform(shape, frame);
            view.draw_shadow(
                shape,
                &parts,
                frame,
                transform,
                px_per_emu * raster.zoom,
                true,
            );
        });
    }

    /// `fill` over `area` (a path in `frame`, before `transform`).
    #[allow(clippy::too_many_arguments)]
    fn pdf_fill_area(
        &mut self,
        surface: &mut Surface<'_>,
        state: &mut PdfState,
        fill_: &Fill,
        area: &BezPath,
        frame: Rect,
        transform: Affine,
        turn: f64,
        px_per_emu: f64,
        zoom: f64,
    ) {
        let Some(outline) = path(area) else {
            return;
        };
        match fill_ {
            Fill::Solid(rgba) => {
                surface.push_transform(&kt(transform));
                surface.set_fill(Some(fill(*rgba)));
                surface.set_stroke(None);
                surface.draw_path(&outline);
                surface.pop();
                return;
            }
            Fill::Gradient(gradient) => {
                if let Some(paint) = pdf_gradient(gradient, frame, turn) {
                    surface.push_transform(&kt(transform));
                    surface.set_fill(Some(PdfFill {
                        paint,
                        opacity: NormalizedF32::ONE,
                        rule: PdfRule::NonZero,
                    }));
                    surface.set_stroke(None);
                    surface.draw_path(&outline);
                    surface.pop();
                    return;
                }
            }
            Fill::Picture(picture) => {
                if let PictureMode::Stretch { insets } = &picture.mode
                    && let Some(found) = state.image_of(&picture.image)
                {
                    let [l, t, r, b] = *insets;
                    let rect = Rect::new(
                        frame.x0 + l * frame.width(),
                        frame.y0 + t * frame.height(),
                        frame.x1 - r * frame.width(),
                        frame.y1 - b * frame.height(),
                    );
                    if rect.width() > 0.0 && rect.height() > 0.0 {
                        let alpha = if picture.alpha.is_finite() {
                            picture.alpha.clamp(0.0, 1.0)
                        } else {
                            1.0
                        };
                        surface.push_transform(&kt(transform));
                        surface.push_clip_path(&outline, &PdfRule::NonZero);
                        pdf_picture(surface, found, rect, picture.crop, f64::from(alpha));
                        surface.pop();
                        surface.pop();
                    }
                    return;
                }
                if matches!(picture.mode, PictureMode::Stretch { .. }) {
                    // A picture that cannot be decoded is not drawn.
                    return;
                }
            }
        }
        // The rest is drawn by the renderer into a picture of its own.
        let area_box = bounds_of(transform, area.bounding_box());
        let at_zoom = zoom;
        self.raster(surface, area_box, at_zoom, |view, raster| {
            let mapped = raster.path(area);
            let frame = raster.rect(frame);
            view.fill_area(
                fill_,
                &mapped,
                frame,
                raster.transform(transform),
                FillAt {
                    turn,
                    px_per_emu: px_per_emu * raster.zoom,
                },
            );
        });
    }

    /// A table: cell fills, texts, grid lines and diagonals, as
    /// `draw_table` draws them.
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn pdf_table(
        &mut self,
        surface: &mut Surface<'_>,
        state: &mut PdfState,
        shape: &Shape,
        cells: &[LaidCell],
        lines: Option<(&aster_slides::Table, &(Vec<f64>, Vec<f64>))>,
        frame: Rect,
        transform: Affine,
        px_per_emu: f64,
        zoom: f64,
    ) {
        let at = |cell: &LaidCell| cell.rect + frame.origin().to_vec2();
        for cell in cells {
            if let Some(cell_fill) = &cell.fill {
                let rect = at(cell);
                self.pdf_fill_area(
                    surface,
                    state,
                    cell_fill,
                    &rect.to_path(0.1),
                    rect,
                    transform,
                    0.0,
                    px_per_emu,
                    zoom,
                );
            }
        }
        surface.push_transform(&kt(transform));
        for cell in cells {
            let rect = at(cell);
            let Some(clip) = path(&rect) else {
                continue;
            };
            surface.push_clip_path(&clip, &PdfRule::NonZero);
            // A cell's text runs the way it says about the cell's middle.
            let turn =
                super::table_layout::cell_turn(cell.direction, (rect.width(), rect.height()));
            surface.push_transform(&kt(Affine::translate((rect.x0, rect.y0)) * turn));
            for (x, y, paragraph) in &cell.texts {
                pdf_body_paragraph(surface, &mut state.fonts, paragraph, *x, *y, cell.direction);
            }
            surface.pop();
            surface.pop();
        }
        let origin = frame.origin();
        let line = |surface: &mut Surface<'_>, outline: &Outline, a: (f64, f64), b: (f64, f64)| {
            let mut segment = BezPath::new();
            segment.move_to(a);
            segment.line_to(b);
            if let Some(shape) = path(&segment) {
                let px = (outline.width as f64 * px_per_emu).max(HAIRLINE);
                surface.set_fill(None);
                surface.set_stroke(Some(pdf_stroke_of(outline, px)));
                surface.draw_path(&shape);
                surface.set_stroke(None);
            }
        };
        if let Some((table, (xs, ys))) = lines {
            for run in table.edge_grid().segments() {
                let (Some(from), Some(to)) = (
                    if run.horizontal {
                        xs.get(run.from)
                    } else {
                        ys.get(run.from)
                    },
                    if run.horizontal {
                        xs.get(run.to)
                    } else {
                        ys.get(run.to)
                    },
                ) else {
                    continue;
                };
                let fixed = if run.horizontal {
                    ys.get(run.line)
                } else {
                    xs.get(run.line)
                };
                let Some(fixed) = fixed else {
                    continue;
                };
                let (a, b) = if run.horizontal {
                    (
                        (origin.x + from, origin.y + fixed),
                        (origin.x + to, origin.y + fixed),
                    )
                } else {
                    (
                        (origin.x + fixed, origin.y + from),
                        (origin.x + fixed, origin.y + to),
                    )
                };
                line(surface, &run.outline, a, b);
            }
        }
        for cell in cells {
            let rect = at(cell);
            let [down, up] = &cell.diagonals;
            if let Some(outline) = down {
                line(surface, outline, (rect.x0, rect.y0), (rect.x1, rect.y1));
            }
            if let Some(outline) = up {
                line(surface, outline, (rect.x0, rect.y1), (rect.x1, rect.y0));
            }
        }
        surface.pop();
        let _ = shape;
    }
}

/// A picture stretched over `rect` (before the surface's transform), cut by
/// `crop` (the share cut off each side). The caller clips to what the
/// picture may cover; a picture that is cropped or padded is clipped to
/// `rect` here.
fn pdf_picture(surface: &mut Surface<'_>, found: Image, rect: Rect, crop: [f64; 4], alpha: f64) {
    let [l, t, r, b] = crop;
    let keep_w = (1.0 - l - r).max(1e-3);
    let keep_h = (1.0 - t - b).max(1e-3);
    let (full_w, full_h) = (rect.width() / keep_w, rect.height() / keep_h);
    let (x0, y0) = (rect.x0 - l * full_w, rect.y0 - t * full_h);
    let cropped = crop.iter().any(|c| c.abs() > 1e-6);
    let mut pushed = 0;
    if cropped && let Some(clip) = path(&rect) {
        surface.push_clip_path(&clip, &PdfRule::NonZero);
        pushed += 1;
    }
    if alpha < 1.0
        && let Some(opacity) = NormalizedF32::new(alpha as f32)
    {
        surface.push_opacity(opacity);
        pushed += 1;
    }
    if let Some(size) = Size::from_wh(full_w as f32, full_h as f32) {
        surface.push_transform(&Transform::from_translate(x0 as f32, y0 as f32));
        surface.draw_image(found, size);
        surface.pop();
    }
    for _ in 0..pushed {
        surface.pop();
    }
}

/// The paint of a linear or `circle` path gradient, in the coordinates of
/// the shape's frame; `None` for the rectangular kinds, which are drawn as
/// pictures.
fn pdf_gradient(gradient: &Gradient, frame: Rect, turn: f64) -> Option<Paint> {
    let stops: Vec<(f32, Rgba8)> = gradient
        .stops
        .iter()
        .map(|(position, rgba)| (position.clamp(0.0, 1.0), *rgba))
        .collect();
    match stops.as_slice() {
        [] => return None,
        [(_, only)] => return Some(fill(*only).paint),
        _ => {}
    }
    let list: Vec<Stop> = stops
        .iter()
        .map(|(position, rgba)| Stop {
            offset: NormalizedF32::new(*position).unwrap_or(NormalizedF32::ZERO),
            color: rgb::Color::new(rgba[0], rgba[1], rgba[2]).into(),
            opacity: NormalizedF32::new(f32::from(rgba[3]) / 255.0).unwrap_or(NormalizedF32::ONE),
        })
        .collect();
    let (w, h) = (frame.width().max(1e-6), frame.height().max(1e-6));
    let unit = Affine::translate((frame.x0, frame.y0)) * Affine::scale_non_uniform(w, h);
    match gradient.path {
        None => {
            let turn = if gradient.rotate_with_shape {
                0.0
            } else {
                turn
            };
            let (sin, cos) = (gradient.angle - turn).to_radians().sin_cos();
            let (start, end, transform) = if gradient.scaled {
                let half = (cos.abs() + sin.abs()) / 2.0;
                (
                    (0.5 - cos * half, 0.5 - sin * half),
                    (0.5 + cos * half, 0.5 + sin * half),
                    unit,
                )
            } else {
                let half = (w * cos.abs() + h * sin.abs()) / 2.0;
                let center = frame.center();
                (
                    (center.x - cos * half, center.y - sin * half),
                    (center.x + cos * half, center.y + sin * half),
                    Affine::IDENTITY,
                )
            };
            if (start.0 - end.0).abs() + (start.1 - end.1).abs() < 1e-9 {
                return None;
            }
            Some(
                LinearGradient {
                    x1: start.0 as f32,
                    y1: start.1 as f32,
                    x2: end.0 as f32,
                    y2: end.1 as f32,
                    transform: kt(transform),
                    spread_method: SpreadMethod::Pad,
                    stops: list,
                    anti_alias: false,
                }
                .into(),
            )
        }
        Some(GradientPath::Circle) => {
            let (fx, fy) = gradient.focus_point();
            let radius = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)]
                .iter()
                .map(|(x, y)| (x - fx).hypot(y - fy))
                .fold(0.0_f64, f64::max)
                .max(1e-3);
            Some(
                RadialGradient {
                    fx: fx as f32,
                    fy: fy as f32,
                    fr: 0.0,
                    cx: fx as f32,
                    cy: fy as f32,
                    cr: radius as f32,
                    transform: kt(unit),
                    spread_method: SpreadMethod::Pad,
                    stops: list,
                    anti_alias: false,
                }
                .into(),
            )
        }
        Some(GradientPath::Rect | GradientPath::Shape) => {
            let _ = sample;
            None
        }
    }
}

/// Where a link goes, if a PDF can follow it.
pub(super) fn target_of(link: &Link) -> Option<PdfTarget> {
    match &link.kind {
        LinkKind::Address(url) if aster_platform::links::is_openable(url) => {
            Some(PdfTarget::Url(url.clone()))
        }
        LinkKind::Next => Some(PdfTarget::Next),
        LinkKind::Previous => Some(PdfTarget::Previous),
        LinkKind::First => Some(PdfTarget::First),
        LinkKind::Last => Some(PdfTarget::Last),
        // A slide, by its id: the exporter looks it up.
        LinkKind::Slide(id) => Some(PdfTarget::SlideId(*id)),
        _ => None,
    }
}

pub(super) fn push_link(links: &mut Vec<PdfLink>, area: Rect, target: &PdfTarget, page: Rect) {
    let area = area.intersect(page);
    if area.width() > 0.01 && area.height() > 0.01 && links.len() < 10_000 {
        links.push(PdfLink {
            rect: [
                area.x0 / UNITS,
                area.y0 / UNITS,
                area.x1 / UNITS,
                area.y1 / UNITS,
            ],
            target: target.clone(),
        });
    }
}
