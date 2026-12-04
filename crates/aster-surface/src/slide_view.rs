//! A presentation on screen: a strip of slide thumbnails on the left and the
//! current slide, fitted, on the right; and the editor of that slide (see
//! [`editing`]): shapes are selected, moved and resized, text is typed into
//! text boxes and placeholders, slides are added, copied, moved and
//! deleted, and every change can be undone. In a slide show the current
//! slide fills the window on black.
//!
//! A slide is drawn in its own colours whatever the theme of the window:
//! its background, the fills and outlines of its shapes, pictures, tables,
//! and text in its colours and fonts. Charts, diagrams and pictures in
//! formats we do not decode are labelled boxes. Laid-out slides are kept
//! per size, so moving through the slides and scrolling the strip do not
//! lay text out again; pictures are decoded once.

mod adjust;
#[cfg(test)]
mod adjust_tests;
mod animate;
#[cfg(test)]
mod animate_tests;
mod editing;
mod export;
mod fill_commands;
mod fill_more;
#[cfg(test)]
mod fill_tests;
mod fills;
#[cfg(test)]
mod look_tests;
mod mixed;
mod rotate;
mod runs;
mod shadow;
mod shadow_commands;
mod shapes;
mod show;
mod show_behave;
mod show_commands;
mod show_links;
mod show_look;
mod show_masks;
mod show_paint;
mod show_preview;
mod show_transition;
mod styling;

use std::collections::HashMap;
use std::sync::Arc;

use aster_slides::{
    Align as SlideAlign, Anchor, EMU_PER_POINT, Fill, Geometry, LineSpacing, Outline, Presentation,
    Role, Shape, Slide, Table, TextBody,
};

pub use adjust::AdjustSpec;
pub use animate::AddEffect;
use aster_text::{
    Align, Extra, Family, LineRule, Paragraph, Rules, Shaper, Spec, Style as TextStyle,
};
pub use editing::CellMargins;
pub use editing::SlideEdit;
pub use editing::{AlignEdge, CaretMove, Cursor, NewShape, Selection, TextFormat, TextLook};
pub use editing::{BackgroundState, SlideSelect};
pub use editing::{
    BoxOptions, BulletChoice, BulletState, CharState, IndentState, NUMBER_SCHEMES, Strike,
};
pub use editing::{FindOptions, Match, MatchPlace, SlideText, TextAddress, slide_texts};
pub use editing::{LinkFollow, LinkHint, LinkState, LinkTarget};
pub(crate) use export::{MAX_PICTURE_WIDTH, NotesPages, PdfLink, PdfState, PdfTarget};
pub use fill_commands::{ArrowEnd, MAX_GRADIENT_STOPS};
pub use fill_more::{FillKind, MAX_FILL_PICTURE_BYTES, PictureFillError, Shared};
pub use show::{Blank, ShowClick, ShowMove, ShowStatus};
pub use show_commands::AnimationScope;
pub use show_preview::{Picture, ShowNext};
pub use show_transition::is_real as transition_is_drawn;
pub use styling::{FillState, LineEnds, LineStyle, MAX_LINE_POINTS, MIN_LINE_POINTS};
use vello_cpu::kurbo::{Affine, BezPath, Line, Rect, Shape as _, Stroke};
use vello_cpu::peniko::{Color, Fill as FillRule};
use vello_cpu::{Glyph, Pixmap, RenderContext, Resources};

use crate::picture::{ImageCache, draw_image};
use crate::preview::draw_text;
use crate::text_surface::{DEFAULT_LANGUAGE, HAN_FALLBACK_FAMILIES, Rgba8};

/// Width of the thumbnail strip and of a thumbnail, logical pixels.
const STRIP_WIDTH: f64 = 196.0;
const THUMB_WIDTH: f64 = 148.0;
const THUMB_GAP: f64 = 14.0;
/// Below this window width the strip is not shown.
const STRIP_MIN_WINDOW: f64 = 560.0;
const MARGIN: f64 = 28.0;
/// Laid-out slides kept; past this the cache starts over.
const CACHE_LIMIT: usize = 96;
const LINE_HEIGHT: f32 = 1.2;

const PAGE: Rgba8 = [0xff, 0xff, 0xff, 0xff];
const PAGE_TEXT: Rgba8 = [0x1f, 0x1f, 0x1f, 0xff];
const PAGE_LINE: Rgba8 = [0x8a, 0x8a, 0x8a, 0xff];
const PAGE_BOX: Rgba8 = [0xee, 0xee, 0xee, 0xff];
const PAGE_LABEL: Rgba8 = [0x70, 0x70, 0x70, 0xff];

fn color(rgba: Rgba8) -> Color {
    Color::from_rgba8(rgba[0], rgba[1], rgba[2], rgba[3])
}

/// Colours around the slides and the words on placeholder boxes.
#[derive(Clone, Debug, PartialEq)]
pub struct SlideStyle {
    pub background: Rgba8,
    pub strip: Rgba8,
    pub hairline: Rgba8,
    pub text: Rgba8,
    pub secondary: Rgba8,
    pub accent: Rgba8,
    /// Shown on boxes where a picture, table, chart or other graphic is.
    pub picture: String,
    pub table: String,
    pub chart: String,
    pub graphic: String,
    /// Shown in empty placeholders while editing: a title's, a subtitle's,
    /// any other's.
    pub prompt_title: String,
    pub prompt_subtitle: String,
    pub prompt_text: String,
}

impl Default for SlideStyle {
    fn default() -> Self {
        Self {
            background: [0xf3, 0xf3, 0xf3, 0xff],
            strip: [0xfa, 0xfa, 0xfa, 0xff],
            hairline: [0xe3, 0xe3, 0xe3, 0xff],
            text: [0x1f, 0x1f, 0x1f, 0xff],
            secondary: [0x6b, 0x6b, 0x6b, 0xff],
            accent: [0x7c, 0x5c, 0xe0, 0xff],
            picture: "Picture".to_owned(),
            table: "Table".to_owned(),
            chart: "Chart".to_owned(),
            graphic: "Graphic".to_owned(),
            prompt_title: "Click to add title".to_owned(),
            prompt_subtitle: "Click to add subtitle".to_owned(),
            prompt_text: "Click to add text".to_owned(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Drawn {
    current: usize,
    strip_scroll: f64,
    size: (u16, u16),
    scale: f32,
    revision: u64,
    caret_on: bool,
}

/// A slide's texts laid out for one page width.
struct LaidSlide {
    shapes: Vec<LaidShape>,
}

#[derive(Clone)]
struct LaidShape {
    /// Index into the slide's shapes.
    index: usize,
    /// Paragraph boxes: position inside the text area (physical pixels from
    /// the shape's top-left) and the laid-out text.
    texts: Vec<(f64, f64, Paragraph)>,
    /// Where each paragraph of its text is, for the caret and clicks.
    paras: Vec<LaidPara>,
    label: Option<Paragraph>,
    /// A table's cells.
    cells: Vec<LaidCell>,
    /// A table's column and row lines: x and y of each from the frame's
    /// top-left, rows grown to fit their text.
    grid: Option<(Vec<f64>, Vec<f64>)>,
    /// Drawn: it has text, a fill, an outline, a picture or a box.
    visible: bool,
}

/// One paragraph of a shape's text, physical pixels from the shape's
/// top-left.
#[derive(Clone)]
struct LaidPara {
    x: f64,
    y: f64,
    /// The room for its lines.
    width: f64,
    height: f64,
    align: SlideAlign,
    /// `None` for an empty paragraph.
    laid: Option<Paragraph>,
}

/// A table cell placed in its table's frame.
#[derive(Clone)]
struct LaidCell {
    /// Its row and column.
    at: (usize, usize),
    /// Physical pixels from the frame's top-left.
    rect: Rect,
    fill: Option<Fill>,
    /// The cell's diagonal lines: top left to bottom right, bottom left to
    /// top right. Its sides are drawn from the table's edge grid, where the
    /// cells that meet agree on one line.
    diagonals: [Option<Outline>; 2],
    /// Relative to the cell's top-left.
    texts: Vec<(f64, f64, Paragraph)>,
}

pub struct SlideView {
    presentation: Arc<Presentation>,
    current: usize,
    strip_scroll: f64,
    /// Wheel movement over the slide not yet turned into a page step.
    wheel: f64,
    width: u16,
    height: u16,
    scale: f32,
    style: SlideStyle,
    shaper: Shaper,
    /// By slide and page width in physical pixels.
    laid: HashMap<(usize, u32), Arc<LaidSlide>>,
    numbers: HashMap<(usize, bool), Arc<Paragraph>>,
    ctx: RenderContext,
    pixmap: Pixmap,
    resources: Resources,
    glyphs: Vec<Glyph>,
    drawn: Option<Drawn>,
    images: ImageCache,
    charts: crate::doc_graphic::ChartCache,
    // --- Editing (see `editing`) ---
    selection: Selection,
    /// A composition not committed yet, and its caret.
    preedit: Option<(String, Option<(usize, usize)>)>,
    drag: Option<editing::Drag>,
    caret_on: bool,
    ime_area: (f64, f64, f64, f64),
    history: editing::History,
    /// Counts every change to what is drawn.
    revision: u64,
    /// In a slide show.
    presenting: bool,
    /// The thumbnails have the keyboard: keys act on slides, not shapes.
    strip_focus: bool,
    /// Where the caret goes up and down from, physical pixels.
    goal_x: Option<f64>,
    /// What the last find looked for.
    search: editing::SearchState,
    /// Which view this is and how far its clip was pasted.
    pasting: editing::clipboard::Pasting,
    /// The slide show in progress (see `show`).
    show: show::ShowState,
    /// The slides selected in the strip (the current one is always one of
    /// them) and the one a range from the keyboard or Shift+click starts at.
    slides_selected: std::collections::BTreeSet<usize>,
    slide_anchor: usize,
    /// Today for date fields; the system's date (UTC) when not set.
    today: Option<aster_slides::fields::Date>,
    /// The time of day for time fields (`set_clock`) and the names of
    /// months and weekdays for the date formats that spell them
    /// (`set_date_words`); without them such fields show what the file
    /// cached.
    clock_time: Option<aster_slides::fields::Time>,
    date_words: Option<Arc<aster_slides::fields::DateWords>>,
    /// Makes the ids of new fields.
    field_seed: u64,
    /// Drawing for export (see `export`): no prompts, no editing.
    exporting: bool,
}

impl SlideView {
    pub fn new(mut presentation: Arc<Presentation>) -> Self {
        // Every slide has an id of its own, for the links that point at it.
        if !presentation.has_slide_ids() {
            Arc::make_mut(&mut presentation).assign_slide_ids();
        }
        let mut shaper = Shaper::new();
        shaper.set_han_fallbacks(&HAN_FALLBACK_FAMILIES);
        Self {
            presentation,
            current: 0,
            strip_scroll: 0.0,
            wheel: 0.0,
            width: 0,
            height: 0,
            scale: 1.0,
            style: SlideStyle::default(),
            shaper,
            laid: HashMap::new(),
            numbers: HashMap::new(),
            ctx: RenderContext::new(1, 1),
            pixmap: Pixmap::new(1, 1),
            resources: Resources::new(),
            glyphs: Vec::new(),
            drawn: None,
            images: ImageCache::default(),
            charts: crate::doc_graphic::ChartCache::default(),
            selection: Selection::None,
            preedit: None,
            drag: None,
            caret_on: true,
            ime_area: (0.0, 0.0, 1.0, 1.0),
            history: editing::History::default(),
            revision: 0,
            presenting: false,
            strip_focus: false,
            goal_x: None,
            search: editing::SearchState::default(),
            pasting: Default::default(),
            show: Default::default(),
            slides_selected: Default::default(),
            slide_anchor: 0,
            today: None,
            clock_time: None,
            date_words: None,
            field_seed: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(1, |d| d.as_nanos() as u64),
            exporting: false,
        }
    }

    pub fn presentation(&self) -> &Arc<Presentation> {
        &self.presentation
    }

    /// Something drawn changed.
    fn touch(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn set_caret_on(&mut self, on: bool) {
        self.caret_on = on;
    }

    pub fn is_composing(&self) -> bool {
        self.preedit.is_some()
    }

    /// Where the input method's candidate window goes: at the caret.
    pub fn ime_cursor_area(&mut self) -> (f64, f64, f64, f64) {
        if self.needs_render() {
            self.render();
        }
        self.ime_area
    }

    pub fn current(&self) -> usize {
        self.current
    }

    pub fn count(&self) -> usize {
        self.presentation.slides.len()
    }

    /// The words charts write themselves, in the interface language.
    pub fn set_chart_words(&mut self, words: crate::sheet_view::ChartWords) {
        self.charts.set_words(words);
        self.drawn = None;
    }

    pub fn set_style(&mut self, style: SlideStyle) {
        if style != self.style {
            self.style = style;
            self.laid.clear();
            self.numbers.clear();
            self.drawn = None;
        }
    }

    pub fn resize(&mut self, width: u16, height: u16, scale: f32) {
        if (width, height) == (self.width, self.height) && scale == self.scale {
            return;
        }
        if scale != self.scale {
            self.numbers.clear();
        }
        self.width = width;
        self.height = height;
        self.scale = scale;
        self.ctx = RenderContext::new(width.max(1), height.max(1));
        self.pixmap = Pixmap::new(width.max(1), height.max(1));
        self.drawn = None;
        self.clamp_strip();
    }

    pub fn size(&self) -> (u16, u16, f32) {
        (self.width, self.height, self.scale)
    }

    fn s(&self) -> f64 {
        f64::from(self.scale)
    }

    fn shows_strip(&self) -> bool {
        !self.presenting && f64::from(self.width) / self.s() >= STRIP_MIN_WINDOW
    }

    fn strip_width(&self) -> f64 {
        if self.shows_strip() {
            STRIP_WIDTH * self.s()
        } else {
            0.0
        }
    }

    /// Height of a thumbnail plus its gap, physical pixels.
    fn thumb_pitch(&self) -> f64 {
        let (w, h) = self.presentation.size;
        (THUMB_WIDTH * h as f64 / w.max(1) as f64 + THUMB_GAP) * self.s()
    }

    fn strip_height(&self) -> f64 {
        self.thumb_pitch() * self.count() as f64 + THUMB_GAP * self.s()
    }

    fn clamp_strip(&mut self) {
        let max = (self.strip_height() - f64::from(self.height)).max(0.0);
        self.strip_scroll = self.strip_scroll.clamp(0.0, max);
    }

    /// Show slide `index`, and select it alone in the strip. Returns
    /// whether it changed.
    pub fn go_to(&mut self, index: usize) -> bool {
        let moved = self.show_slide(index);
        if moved {
            self.slides_selected.clear();
            self.slides_selected.insert(self.current);
            self.slide_anchor = self.current;
        }
        moved
    }

    /// Show slide `index`, the strip's selection left as it is.
    fn show_slide(&mut self, index: usize) -> bool {
        if self.count() == 0 {
            return false;
        }
        let index = index.min(self.count() - 1);
        if index == self.current {
            return false;
        }
        self.leave_text();
        self.selection = Selection::None;
        self.current = index;
        self.wheel = 0.0;
        self.touch();
        // Keep its thumbnail in view.
        let pitch = self.thumb_pitch();
        let top = THUMB_GAP * self.s() + pitch * index as f64;
        let bottom = top + pitch;
        if top < self.strip_scroll {
            self.strip_scroll = top - THUMB_GAP * self.s();
        } else if bottom > self.strip_scroll + f64::from(self.height) {
            self.strip_scroll = bottom - f64::from(self.height);
        }
        self.clamp_strip();
        true
    }

    pub fn next_slide(&mut self) -> bool {
        self.go_to(self.current + 1)
    }

    pub fn previous_slide(&mut self) -> bool {
        self.current > 0 && self.go_to(self.current - 1)
    }

    pub fn last_slide(&mut self) -> bool {
        self.go_to(self.count().saturating_sub(1))
    }

    /// The thumbnail under a point of the strip (physical pixels).
    fn thumb_at(&self, x: f64, y: f64) -> Option<usize> {
        if x >= self.strip_width() || self.count() == 0 {
            return None;
        }
        let y = y + self.strip_scroll - THUMB_GAP * self.s() / 2.0;
        let index = (y / self.thumb_pitch()).floor();
        (index >= 0.0).then(|| (index as usize).min(self.count() - 1))
    }

    /// Where a slide dragged in the strip to height `y` would go: the gap
    /// before slide `n`.
    fn drop_slot(&self, y: f64) -> usize {
        let y = y + self.strip_scroll - THUMB_GAP * self.s() / 2.0;
        let slot = (y / self.thumb_pitch() + 0.5).floor();
        (slot.max(0.0) as usize).min(self.count())
    }

    /// The wheel: over the strip it scrolls the strip, over the slide it
    /// turns pages. `x` is where the pointer is, physical pixels.
    pub fn wheel(&mut self, x: f64, delta: f64) -> bool {
        if x < self.strip_width() {
            let before = self.strip_scroll;
            self.strip_scroll += delta;
            self.clamp_strip();
            return self.strip_scroll != before;
        }
        self.wheel += delta;
        let step = 90.0 * self.s();
        if self.wheel >= step {
            self.wheel = 0.0;
            return self.next_slide();
        }
        if self.wheel <= -step {
            self.wheel = 0.0;
            return self.previous_slide();
        }
        false
    }

    /// Strip scroll offset and its bound, physical pixels.
    pub fn scroll_range(&self) -> (f64, f64) {
        (
            self.strip_scroll,
            (self.strip_height() - f64::from(self.height)).max(0.0),
        )
    }

    /// The text of the current slide.
    pub fn text(&self) -> String {
        self.presentation
            .slides
            .get(self.current)
            .map(Slide::plain_text)
            .unwrap_or_default()
    }

    /// The current slide's frame on screen, physical pixels.
    fn page_rect(&self) -> Rect {
        let (w, h) = self.presentation.size;
        let (w, h) = (w.max(1) as f64, h.max(1) as f64);
        let margin = if self.presenting {
            0.0
        } else {
            MARGIN * self.s()
        };
        let left = self.strip_width() + margin;
        let avail_w = (f64::from(self.width) - left - margin).max(1.0);
        let avail_h = (f64::from(self.height) - 2.0 * margin).max(1.0);
        let fit = (avail_w / w).min(avail_h / h);
        let (pw, ph) = (w * fit, h * fit);
        let x = left + (avail_w - pw) / 2.0;
        let y = margin + (avail_h - ph) / 2.0;
        Rect::new(x.round(), y.round(), (x + pw).round(), (y + ph).round())
    }

    pub fn needs_render(&self) -> bool {
        self.drawn.as_ref() != Some(&self.state())
    }

    fn state(&self) -> Drawn {
        Drawn {
            current: self.current,
            strip_scroll: self.strip_scroll,
            size: (self.width, self.height),
            scale: self.scale,
            revision: self.revision,
            caret_on: self.caret_on && matches!(self.selection, Selection::Text { .. }),
        }
    }

    /// Slide `index`'s laid-out text is out of date; `None` for all.
    fn forget(&mut self, index: Option<usize>) {
        match index {
            Some(index) => self.laid.retain(|(i, _), _| *i != index),
            None => self.laid.clear(),
        }
        self.touch();
    }

    pub fn render(&mut self) -> &Pixmap {
        if !self.needs_render() {
            return &self.pixmap;
        }
        self.drawn = Some(self.state());
        if self.presenting {
            self.paint_show();
            return &self.pixmap;
        }
        let (w, h) = (f64::from(self.width), f64::from(self.height));
        let s = self.s();
        let style = self.style.clone();
        self.ctx.reset();
        self.ctx.set_fill_rule(FillRule::NonZero);
        self.ctx.set_transform(Affine::IDENTITY);
        self.ctx.set_paint(color(style.background));
        self.ctx.fill_rect(&Rect::new(0.0, 0.0, w, h));

        if self.presenting {
            self.ctx.set_paint(color([0, 0, 0, 0xff]));
            self.ctx.fill_rect(&Rect::new(0.0, 0.0, w, h));
        }
        if self.count() > 0 {
            let page = self.page_rect();
            self.draw_slide(self.current, page, true);
            if !self.presenting {
                self.draw_editing(page);
            }
        }

        if self.shows_strip() {
            let strip = self.strip_width();
            self.ctx.set_paint(color(style.strip));
            self.ctx.fill_rect(&Rect::new(0.0, 0.0, strip, h));
            self.ctx.set_paint(color(style.hairline));
            self.ctx
                .fill_rect(&Rect::new(strip - s.round().max(1.0), 0.0, strip, h));
            self.ctx
                .push_clip_layer(&Rect::new(0.0, 0.0, strip, h).to_path(0.1));
            let pitch = self.thumb_pitch();
            let first = ((self.strip_scroll / pitch).floor().max(0.0)) as usize;
            let (sw, sh) = self.presentation.size;
            let thumb_h = THUMB_WIDTH * sh as f64 / sw.max(1) as f64 * s;
            let thumb_x = (STRIP_WIDTH - THUMB_WIDTH - 12.0) * s;
            for index in first..self.count() {
                let y = THUMB_GAP * s + pitch * index as f64 - self.strip_scroll;
                if y > h {
                    break;
                }
                let rect = Rect::new(
                    thumb_x.round(),
                    y.round(),
                    (thumb_x + THUMB_WIDTH * s).round(),
                    (y + thumb_h).round(),
                );
                self.draw_slide(index, rect, false);
                let selected = index == self.current;
                let in_group = !selected && self.slides_selected.contains(&index);
                if selected || in_group {
                    let border = (2.0 * s).round();
                    self.ctx.set_paint(color(style.accent));
                    self.ctx.set_stroke(Stroke::new(border));
                    self.ctx.stroke_rect(&rect.inset(border * 1.5));
                } else {
                    self.ctx.set_paint(color(style.hairline));
                    self.ctx.set_stroke(Stroke::new(s.round().max(1.0)));
                    self.ctx.stroke_rect(&rect.inset(s / 2.0));
                }
                if selected && self.strip_focus {
                    let border = (2.0 * s).round();
                    self.ctx.set_paint(color(style.accent));
                    self.ctx.set_stroke(Stroke::new(border));
                    self.ctx.stroke_rect(&rect.inset(-border * 1.5));
                }
                let hidden = self.presentation.slides[index].hidden;
                let number = self.number(index, selected || in_group);
                let x = thumb_x - 8.0 * s - f64::from(number.width());
                self.paint(&number, x, y);
                if hidden {
                    // A diagonal across a skipped slide's thumbnail.
                    self.ctx.set_paint(color(style.secondary));
                    self.ctx.set_stroke(Stroke::new(s.max(1.0)));
                    self.ctx.stroke_path(
                        &Line::new((rect.x0, rect.y1), (rect.x1, rect.y0)).to_path(0.1),
                    );
                }
            }
            if let Some(slot) = self.drop_indicator() {
                // Where a dragged slide would go.
                let y = THUMB_GAP * s / 2.0 + pitch * slot as f64 - self.strip_scroll;
                self.ctx.set_paint(color(style.accent));
                self.ctx.fill_rect(&Rect::new(
                    thumb_x - 4.0 * s,
                    y - s,
                    thumb_x + (THUMB_WIDTH + 4.0) * s,
                    y + s,
                ));
            }
            self.ctx.pop_layer();
        }
        self.ctx.flush();
        self.ctx.render(&mut self.pixmap, &mut self.resources);
        &self.pixmap
    }

    fn number(&mut self, index: usize, selected: bool) -> Arc<Paragraph> {
        if let Some(found) = self.numbers.get(&(index, selected)) {
            return found.clone();
        }
        let style = &self.style;
        let text = (index + 1).to_string();
        let paragraph = Arc::new(simple(
            &mut self.shaper,
            &text,
            11.0,
            if selected {
                style.accent
            } else {
                style.secondary
            },
            self.scale,
            Align::End,
        ));
        self.numbers.insert((index, selected), paragraph.clone());
        paragraph
    }

    fn laid_slide(&mut self, index: usize, page: Rect) -> Arc<LaidSlide> {
        let key = (index, page.width().round() as u32);
        if let Some(found) = self.laid.get(&key) {
            return found.clone();
        }
        if self.laid.len() >= CACHE_LIMIT {
            self.laid.clear();
        }
        let px_per_emu = page.width() / self.presentation.size.0.max(1) as f64;
        let presentation = self.presentation.clone();
        let slide = &presentation.slides[index];
        let today = self.today_date();
        let mut shapes = Vec::new();
        for (i, shape) in slide.shapes.iter().enumerate() {
            // Slide number and date fields show what they stand for.
            let live = shape.text.as_ref().and_then(|body| {
                aster_slides::fields::live_body_at(
                    body,
                    index as u32 + presentation.first_slide_number,
                    &aster_slides::fields::Clock {
                        date: today,
                        time: self.clock_time,
                        words: self.date_words.as_deref(),
                    },
                )
            });
            let (texts, paras) = match live.as_ref().or(shape.text.as_ref()) {
                Some(body) => shapes::lay_out_shape_text(&mut self.shaper, shape, body, px_per_emu),
                None => (Vec::new(), Vec::new()),
            };
            let (cells, grid) = match &shape.table {
                Some(table) => {
                    let (cells, xs, ys) = lay_out_table(&mut self.shaper, table, px_per_emu);
                    (cells, Some((xs, ys)))
                }
                None => (Vec::new(), None),
            };
            let label = match shape.role {
                Role::Picture => Some(self.style.picture.clone()),
                Role::Table if shape.table.is_none() => Some(self.style.table.clone()),
                Role::Chart => Some(self.style.chart.clone()),
                Role::Graphic => Some(self.style.graphic.clone()),
                _ => None,
            }
            .map(|label| {
                // Scaled with the page, so thumbnails keep their proportions.
                let size = (12.0 * EMU_PER_POINT * px_per_emu / f64::from(self.scale)) as f32;
                simple(
                    &mut self.shaper,
                    &label,
                    size.max(1.0),
                    PAGE_LABEL,
                    self.scale,
                    Align::Start,
                )
            });
            let visible = !texts.is_empty()
                || !cells.is_empty()
                || label.is_some()
                || shape.fill.is_some()
                || shape.line.is_some()
                || shape.picture.is_some()
                || shape.chart.is_some();
            // Shapes of the layout and master are only drawn; the slide's
            // own are kept for clicks even when there is nothing to draw.
            if !visible && shape.inherited {
                continue;
            }
            shapes.push(LaidShape {
                index: i,
                texts,
                paras,
                label,
                cells,
                grid,
                visible,
            });
        }
        let laid = Arc::new(LaidSlide { shapes });
        self.laid.insert(key, laid.clone());
        laid
    }

    fn draw_slide(&mut self, index: usize, page: Rect, main: bool) {
        let mut laid = self.laid_slide(index, page);
        // The text being typed into, with its composition.
        let show_look = if main && self.presenting {
            self.show.look.clone()
        } else {
            self.show.next_look.clone()
        };
        if main
            && !self.presenting
            && !self.exporting
            && index == self.current
            && let Some(edited) = self.edited_layout(page)
        {
            let mut copy = LaidSlide {
                shapes: laid.shapes.clone(),
            };
            if let Some(slot) = copy.shapes.iter_mut().find(|s| s.index == edited.index) {
                *slot = edited;
            }
            laid = Arc::new(copy);
        }
        let presentation = self.presentation.clone();
        let slide = &presentation.slides[index];
        let px_per_emu = page.width() / presentation.size.0.max(1) as f64;
        let s = self.s();
        // The page, with a soft edge on the big one.
        if main {
            self.ctx.set_paint(color(self.style.hairline));
            self.ctx.fill_rect(&page.inset(s));
        }
        self.ctx.set_paint(color(PAGE));
        self.ctx.fill_rect(&page);
        self.ctx.push_clip_layer(&page.to_path(0.1));
        if let Some(background) = &slide.background {
            self.fill_area(
                background,
                &page.to_path(0.1),
                page,
                Affine::IDENTITY,
                fills::FillAt::flat(px_per_emu),
            );
        }
        // Hairlines stay visible however small the page.
        let min_line = if main { s.max(1.0) * 0.75 } else { 0.5 };
        let prompts = main && !self.presenting && !self.exporting && index == self.current;
        for laid_shape in laid.shapes.iter() {
            if !laid_shape.visible {
                // Nothing to draw but, in an empty placeholder, its prompt.
                if prompts {
                    self.draw_prompt(laid_shape.index, page);
                    self.ctx.set_transform(Affine::IDENTITY);
                }
                continue;
            }
            let shape = &slide.shapes[laid_shape.index];
            let frame = Rect::new(
                page.x0 + shape.frame.x as f64 * px_per_emu,
                page.y0 + shape.frame.y as f64 * px_per_emu,
                page.x0 + (shape.frame.x + shape.frame.width) as f64 * px_per_emu,
                page.y0 + (shape.frame.y + shape.frame.height) as f64 * px_per_emu,
            );
            // In a show, a shape in the middle of an effect (or not shown
            // yet) is drawn in its state.
            let shape_look = show_look
                .as_ref()
                .and_then(|look| look.get(&laid_shape.index));
            let mut layers = 0u32;
            let mut moved = Affine::IDENTITY;
            let whole_pose = shape_look
                .and_then(|look| look.whole)
                .and_then(|part| part.pose);
            if let Some(part) = shape_look.and_then(|look| look.whole) {
                if part.alpha <= 0.0 {
                    continue;
                }
                moved = self.begin_part(&part, frame, page, shape.rotation, &mut layers);
            }
            let transform = moved * shape_transform(shape, frame);
            let parts = shapes::shape_parts(shape, frame);
            self.draw_shadow(shape, &parts, frame, transform, px_per_emu, main);
            // A colour an effect changes the shape to.
            let fill_now = match whole_pose.and_then(|pose| pose.fill) {
                Some([r, g, b]) if shape.fill.is_some() => Some(Fill::Solid([r, g, b, 0xff])),
                _ => shape.fill.clone(),
            };
            if let Some(fill) = &fill_now
                && !shape.geometry.is_line()
            {
                let at = fills::FillAt {
                    turn: shape.rotation,
                    px_per_emu,
                };
                for part in parts.iter().filter(|part| part.fill) {
                    self.fill_area(fill, &part.path, frame, transform, at);
                }
            }
            let mut boxed = laid_shape.label.is_some() && shape.role != Role::Picture;
            if let Some(chart) = &shape.chart {
                // Drawn by the chart code of the workbook, from the values
                // saved with the chart; a point being `scale` pixels.
                let pixels = self.charts.pixmap(
                    chart,
                    frame.width(),
                    frame.height(),
                    px_per_emu * EMU_PER_POINT,
                );
                draw_image(&mut self.ctx, &pixels, frame, None, transform);
                boxed = false;
            }
            if let Some(picture) = &shape.picture {
                match self.images.get(&picture.image) {
                    Some(image) => {
                        // A picture in a shape that is not a rectangle (a
                        // rounded rectangle, an ellipse ...) is cut to it.
                        let clip = shape.geometry != Geometry::Rect && !parts.is_empty();
                        if clip {
                            self.ctx.set_transform(transform);
                            self.ctx.push_clip_layer(&parts[0].path);
                        }
                        draw_image(&mut self.ctx, &image, frame, Some(picture.crop), transform);
                        if clip {
                            self.ctx.pop_layer();
                        }
                    }
                    // A format we do not decode (EMF, TIFF ...): its box.
                    None => boxed = true,
                }
            } else if shape.role == Role::Picture {
                boxed = true;
            }
            // Boxes for what is not drawn: charts, diagrams, pictures that
            // cannot be shown.
            if boxed && let Some(label) = &laid_shape.label {
                self.ctx.set_transform(transform);
                self.ctx.set_paint(color(PAGE_BOX));
                self.ctx.fill_rect(&frame);
                self.ctx.set_paint(color(PAGE_LINE));
                self.ctx.set_stroke(Stroke::new(min_line));
                self.ctx.stroke_rect(&frame);
                // A small picture, such as an icon in front of a line of
                // text, is only a box: its name would spill over the text.
                let fits = f64::from(label.width()) <= frame.width() * 0.9
                    && f64::from(label.height()) <= frame.height() * 0.9;
                if fits {
                    let x = (frame.x0 + frame.x1 - f64::from(label.width())) / 2.0;
                    let y = (frame.y0 + frame.y1 - f64::from(label.height())) / 2.0;
                    self.ctx
                        .set_transform(transform * Affine::translate((x, y)));
                    draw_text(
                        &mut self.ctx,
                        &mut self.resources,
                        label,
                        0.0,
                        label.height(),
                        self.scale,
                        &mut self.glyphs,
                    );
                }
            }
            if !laid_shape.cells.is_empty() {
                let lines = match (&shape.table, &laid_shape.grid) {
                    (Some(table), Some(grid)) => Some((table, grid)),
                    _ => None,
                };
                self.draw_table(
                    &laid_shape.cells,
                    lines,
                    frame,
                    transform,
                    px_per_emu,
                    min_line,
                );
            }
            if let Some(mut line) = shape.line {
                if let Some([r, g, b]) = whole_pose.and_then(|pose| pose.line) {
                    line.color = [r, g, b, line.color[3]];
                }
                let px = (line.width as f64 * px_per_emu).max(min_line);
                self.ctx.set_transform(transform);
                self.ctx.set_paint(color(line.color));
                self.ctx.set_stroke(shapes::stroke_of(&line, px));
                for part in parts.iter().filter(|part| part.stroke) {
                    self.ctx.stroke_path(&shapes::stroke_path(part, &line, px));
                }
                // Arrowheads at the ends of open paths.
                for part in parts.iter().filter(|part| part.stroke) {
                    let Some(((start, head), (end, tail))) = part.ends else {
                        continue;
                    };
                    for (point, direction, arrow) in
                        [(start, head, line.head), (end, tail, line.tail)]
                    {
                        if let Some(arrow) = arrow {
                            self.ctx
                                .fill_path(&shapes::head_path(point, direction, px, arrow));
                        }
                    }
                }
            }
            // Text turns with the shape but is not mirrored by a flip.
            let text_transform = moved * shapes::text_transform(shape, frame);
            for (x, y, paragraph) in &laid_shape.texts {
                let mut text_layers = 0u32;
                let mut para_moved = Affine::IDENTITY;
                let mut tint = whole_pose.and_then(|pose| pose.text);
                if let Some(look) = shape_look
                    && let Some(part) = show::paragraph_part(look, &laid_shape.paras, *y)
                {
                    if part.alpha <= 0.0 {
                        continue;
                    }
                    para_moved =
                        self.begin_part(&part, frame, page, shape.rotation, &mut text_layers);
                    tint = part.pose.and_then(|pose| pose.text).or(tint);
                }
                self.ctx.set_transform(
                    para_moved * text_transform * Affine::translate((frame.x0 + x, frame.y0 + y)),
                );
                match tint {
                    Some(rgb) => show_paint::draw_text_tinted(
                        &mut self.ctx,
                        &mut self.resources,
                        paragraph,
                        self.scale,
                        &mut self.glyphs,
                        rgb,
                    ),
                    None => draw_text(
                        &mut self.ctx,
                        &mut self.resources,
                        paragraph,
                        f32::MIN,
                        f32::MAX,
                        self.scale,
                        &mut self.glyphs,
                    ),
                }
                self.ctx.set_transform(Affine::IDENTITY);
                for _ in 0..text_layers {
                    self.ctx.pop_layer();
                }
            }
            // The prompt of an empty placeholder, at its place in the
            // stacking order.
            if prompts {
                self.draw_prompt(laid_shape.index, page);
                self.ctx.set_transform(Affine::IDENTITY);
            }
            self.ctx.set_transform(Affine::IDENTITY);
            for _ in 0..layers {
                self.ctx.pop_layer();
            }
        }
        self.ctx.set_transform(Affine::IDENTITY);
        self.ctx.pop_layer();
    }

    /// A table's cells: fills, then texts, then the lines between cells over
    /// both (each edge once, as the table's edge grid works it out: a side a
    /// cell sets itself beats the style's, runs of one line are drawn in one
    /// piece so that a dash goes on across cells), then the diagonals.
    #[allow(clippy::type_complexity)]
    fn draw_table(
        &mut self,
        cells: &[LaidCell],
        lines: Option<(&Table, &(Vec<f64>, Vec<f64>))>,
        frame: Rect,
        transform: Affine,
        px_per_emu: f64,
        min_line: f64,
    ) {
        let at = |cell: &LaidCell| cell.rect + frame.origin().to_vec2();
        for cell in cells {
            if let Some(fill) = &cell.fill {
                let rect = at(cell);
                self.fill_area(
                    fill,
                    &rect.to_path(0.1),
                    rect,
                    transform,
                    fills::FillAt::flat(px_per_emu),
                );
            }
        }
        for cell in cells {
            let rect = at(cell);
            self.ctx.push_clip_layer(&transform_path(transform, rect));
            for (x, y, paragraph) in &cell.texts {
                self.ctx
                    .set_transform(transform * Affine::translate((rect.x0 + x, rect.y0 + y)));
                draw_text(
                    &mut self.ctx,
                    &mut self.resources,
                    paragraph,
                    f32::MIN,
                    f32::MAX,
                    self.scale,
                    &mut self.glyphs,
                );
            }
            self.ctx.set_transform(Affine::IDENTITY);
            self.ctx.pop_layer();
        }
        self.ctx.set_transform(transform);
        let origin = frame.origin();
        let stroke = |ctx: &mut RenderContext, outline: &Outline, a: (f64, f64), b: (f64, f64)| {
            ctx.set_paint(color(outline.color));
            ctx.set_stroke(shapes::stroke_of(
                outline,
                (outline.width as f64 * px_per_emu).max(min_line),
            ));
            ctx.stroke_path(&Line::new(a, b).to_path(0.1));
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
                stroke(&mut self.ctx, &run.outline, a, b);
            }
        }
        for cell in cells {
            let rect = at(cell);
            let [down, up] = &cell.diagonals;
            if let Some(outline) = down {
                stroke(
                    &mut self.ctx,
                    outline,
                    (rect.x0, rect.y0),
                    (rect.x1, rect.y1),
                );
            }
            if let Some(outline) = up {
                stroke(
                    &mut self.ctx,
                    outline,
                    (rect.x0, rect.y1),
                    (rect.x1, rect.y0),
                );
            }
        }
        self.ctx.set_transform(Affine::IDENTITY);
    }

    fn paint(&mut self, paragraph: &Paragraph, x: f64, y: f64) {
        self.ctx.set_transform(Affine::translate((x, y)));
        draw_text(
            &mut self.ctx,
            &mut self.resources,
            paragraph,
            0.0,
            paragraph.height(),
            self.scale,
            &mut self.glyphs,
        );
        self.ctx.set_transform(Affine::IDENTITY);
    }

    /// Render and encode as PNG, for tests and `--dump`.
    pub fn encode_png(&mut self) -> Result<Vec<u8>, String> {
        let (width, height) = (self.width.max(1), self.height.max(1));
        self.drawn = None;
        let data = self.render().data().to_vec();
        Pixmap::from_parts(data, width, height)
            .into_png()
            .map_err(|err| err.to_string())
    }
}

/// Rotation and flips about the frame's centre.
fn shape_transform(shape: &Shape, frame: Rect) -> Affine {
    let center = frame.center();
    let mut transform = Affine::IDENTITY;
    if shape.flip_h || shape.flip_v {
        let (sx, sy) = (
            if shape.flip_h { -1.0 } else { 1.0 },
            if shape.flip_v { -1.0 } else { 1.0 },
        );
        transform = Affine::translate(center.to_vec2())
            * Affine::scale_non_uniform(sx, sy)
            * Affine::translate(-center.to_vec2());
    }
    if shape.rotation != 0.0 {
        transform = Affine::rotate_about(shape.rotation.to_radians(), center) * transform;
    }
    transform
}

/// Lay out a text body inside a frame `width` × `height` physical pixels:
/// positions relative to the frame's top-left.
fn lay_out_text(
    shaper: &mut Shaper,
    body: &TextBody,
    width: f64,
    height: f64,
    px_per_emu: f64,
) -> (Vec<(f64, f64, Paragraph)>, Vec<LaidPara>) {
    let (mut out, mut paras, used) = lay_out_paragraphs(shaper, body, width, px_per_emu);
    let shift = anchor_shift(body, height, used, px_per_emu);
    if shift != 0.0 {
        for (_, y, _) in &mut out {
            *y += shift;
        }
        for para in &mut paras {
            para.y += shift;
        }
    }
    (out, paras)
}

/// How far down a body's text goes for its vertical anchor in a frame of
/// `height`, `used` being the height of the text.
fn anchor_shift(body: &TextBody, height: f64, used: f64, px_per_emu: f64) -> f64 {
    let top = body.insets[1] as f64 * px_per_emu;
    let bottom = body.insets[3] as f64 * px_per_emu;
    let room = height - top - bottom;
    match body.anchor {
        Anchor::Top => 0.0,
        Anchor::Middle => (room - used) / 2.0,
        Anchor::Bottom => room - used,
    }
}

/// Move laid-out paragraphs to the body's vertical anchor.
fn anchor(
    out: &mut [(f64, f64, Paragraph)],
    body: &TextBody,
    height: f64,
    used: f64,
    px_per_emu: f64,
) {
    let shift = anchor_shift(body, height, used, px_per_emu);
    if shift != 0.0 {
        for (_, y, _) in out {
            *y += shift;
        }
    }
}

/// The font a run asks for, then its East Asian font, then the system's.
fn family(run: &aster_slides::Run) -> Family {
    let names: Vec<String> = [run.font.as_deref(), run.east_asian_font.as_deref()]
        .into_iter()
        .flatten()
        .map(|name| {
            name.chars()
                .filter(|c| !matches!(c, '"' | ',' | ';'))
                .collect::<String>()
        })
        .filter(|name| !name.trim().is_empty())
        .map(|name| format!("\"{}\"", name.trim()))
        .collect();
    if names.is_empty() {
        Family::SystemUi
    } else {
        Family::List(format!("{}, system-ui", names.join(", ")).into())
    }
}

/// Superscript and subscript text is drawn at this share of its size.
const SHIFTED_SIZE: f32 = 2.0 / 3.0;

fn run_style(run: &aster_slides::Run, size: f32) -> TextStyle {
    // Raised or lowered text is smaller, and moves by a share of the size
    // it would have had.
    let (size, rise) = if run.baseline == 0.0 {
        (size, 0.0)
    } else {
        (size * SHIFTED_SIZE, size * run.baseline / 100.0)
    };
    TextStyle {
        family: family(run),
        size: size.max(0.5),
        color: run.color.unwrap_or(PAGE_TEXT),
        bold: run.bold,
        italic: run.italic,
        // Other kinds of underline and a double strikethrough are drawn
        // from the layout's decorations (see `runs`).
        underline: run.underline && run.underline_kind == aster_slides::UnderlineKind::Single,
        strike: run.strike && !run.strike_double,
        rise,
    }
}

/// How the lines of a paragraph are spaced, for text `size` pixels high: the
/// rule, the line height factor the rule `Legacy` takes, and the height of an
/// empty line. Single spacing is what text has always been laid out with
/// (1.2 times the size, never less than the font's ascent and descent);
/// more is that times the share; less is a fixed height of that share of
/// 1.2 times the size; exact spacing a fixed height. The body's reduction
/// (see [`TextBody::line_reduction`]) comes off the share.
fn line_rule(
    spacing: LineSpacing,
    reduction: f64,
    one_point: f64,
    size: f64,
) -> (LineRule, f32, f64) {
    match spacing {
        LineSpacing::Percent(share) => {
            let share = (f64::from(share) - reduction).max(0.05);
            let height = size * f64::from(LINE_HEIGHT) * share;
            if share >= 1.0 {
                (LineRule::Legacy, LINE_HEIGHT * share as f32, height)
            } else {
                (LineRule::Exactly(height as f32), LINE_HEIGHT, height)
            }
        }
        LineSpacing::Points(points) => {
            let height = f64::from(points) * one_point * (1.0 - reduction);
            (LineRule::Exactly(height as f32), LINE_HEIGHT, height)
        }
    }
}

/// Lay out a body's paragraphs from the top of its text area; returns them
/// (relative to the frame's top-left, physical pixels) and the height the
/// text takes.
fn lay_out_body(
    shaper: &mut Shaper,
    body: &TextBody,
    frame_width: f64,
    px_per_emu: f64,
) -> (Vec<(f64, f64, Paragraph)>, f64) {
    let (out, _, used) = lay_out_paragraphs(shaper, body, frame_width, px_per_emu);
    (out, used)
}

/// Lay out a body's paragraphs from the top of its text area: the boxes to
/// draw (bullets and text), where each paragraph is, and the height the
/// text takes.
fn lay_out_paragraphs(
    shaper: &mut Shaper,
    body: &TextBody,
    frame_width: f64,
    px_per_emu: f64,
) -> (Vec<(f64, f64, Paragraph)>, Vec<LaidPara>, f64) {
    let [left, top, right, _] = body.insets.map(|inset| inset as f64 * px_per_emu);
    let width = frame_width - left - right;
    let one_point = EMU_PER_POINT * px_per_emu;
    let points_to_px = one_point * f64::from(body.font_scale);
    let reduction = f64::from(body.line_reduction);
    let mut out: Vec<(f64, f64, Paragraph)> = Vec::new();
    let mut paras: Vec<LaidPara> = Vec::new();
    let mut y = 0.0;
    // The space the paragraph before asks for after it.
    let mut after = 0.0;
    for (n, paragraph) in body.paragraphs.iter().enumerate() {
        let margin = paragraph.margin as f64 * px_per_emu;
        let indent = paragraph.indent as f64 * px_per_emu;
        let pieces = runs::pieces(paragraph, points_to_px, body.link_color);
        let text = pieces.text.clone();
        let size = (f64::from(paragraph.size()) * points_to_px) as f32;
        // Space before the first paragraph is not kept, as in PowerPoint.
        let text_points = paragraph.size() * body.font_scale;
        let spaced = |space: aster_slides::ParaSpace| {
            f64::from(space.points(text_points)) * one_point * (1.0 - reduction)
        };
        if n > 0 {
            y += after + spaced(paragraph.space_before);
        }
        after = spaced(paragraph.space_after);
        let (rule, factor, empty_line) = line_rule(
            paragraph.line_spacing,
            reduction,
            one_point,
            f64::from(size),
        );
        if text.is_empty() {
            // An empty line still takes its height.
            let height = empty_line;
            let x = left + (margin + indent.min(0.0)).max(0.0).max(margin);
            paras.push(LaidPara {
                x,
                y: top + y,
                width: (width - (x - left)).max(1.0),
                height,
                align: paragraph.align,
                laid: None,
            });
            y += height;
            continue;
        }
        let spans = pieces.spans;
        let base = spans
            .first()
            .map(|span| span.style.clone())
            .unwrap_or_else(|| style(size, false, false, false));
        let language = aster_text::segment::guess_language(&text, DEFAULT_LANGUAGE);
        // The bullet hangs in the indent; text starts after it when the
        // bullet is wider than the indent leaves room for.
        let mut margin = margin;
        if let Some(bullet) = &paragraph.bullet {
            let first_size = paragraph
                .runs
                .first()
                .map_or(size, |run| (f64::from(run.size) * points_to_px) as f32);
            let (bullet, mark_style) = runs::bullet_mark(
                paragraph,
                bullet,
                paragraph.runs.first(),
                first_size,
                points_to_px,
            );
            let mark = shaper.lay_out(&Spec {
                text: &bullet,
                base: mark_style,
                spans: &[],
                language,
                width: None,
                scale: 1.0,
                line_height: LINE_HEIGHT,
                align: Align::Start,
                rules: Rules::for_language(language),
            });
            let bullet_x = (margin + indent).max(0.0);
            let after = bullet_x + f64::from(mark.width()) + f64::from(first_size) * 0.3;
            margin = margin.max(after);
            out.push((left + bullet_x, top + y, mark));
        }
        let text_width = (width - margin).max(1.0);
        // Sizes in `Style` are logical; the layout here is already in
        // physical pixels, so scale is 1.
        let laid = shaper.lay_out_with(
            &Spec {
                text: &text,
                base,
                spans: &spans,
                language,
                width: body.wrap.then_some(text_width as f32),
                scale: 1.0,
                line_height: factor,
                align: match paragraph.align {
                    SlideAlign::Left | SlideAlign::Justify => Align::Start,
                    SlideAlign::Center => Align::Center,
                    SlideAlign::Right => Align::End,
                },
                rules: Rules::for_language(language),
            },
            &Extra {
                line: rule,
                decor: &pieces.decor,
                spacing: &pieces.spacing,
                shading: &pieces.shading,
                ..Extra::default()
            },
        );
        let x = left + margin;
        let h = f64::from(laid.height());
        paras.push(LaidPara {
            x,
            y: top + y,
            width: text_width,
            height: h,
            align: paragraph.align,
            laid: Some(laid.clone()),
        });
        out.push((x, top + y, laid));
        y += h;
    }
    (out, paras, y)
}

/// Paragraphs laid out from the top of a text area, and the height they
/// take.
type LaidBody = (Vec<(f64, f64, Paragraph)>, f64);

/// A table's cells placed in its frame (physical pixels from the frame's
/// top-left), rows grown to fit their text as PowerPoint does.
fn lay_out_table(
    shaper: &mut Shaper,
    table: &Table,
    px_per_emu: f64,
) -> (Vec<LaidCell>, Vec<f64>, Vec<f64>) {
    let mut xs = vec![0.0];
    for width in &table.columns {
        xs.push(xs.last().copied().unwrap_or(0.0) + *width as f64 * px_per_emu);
    }
    let cols = table.columns.len();
    let width_of = |c: usize, span: u32| {
        let end = (c + span.max(1) as usize).min(cols);
        xs[end] - xs[c.min(cols)]
    };
    // Lay out every shown cell's text at its width first, to know how tall
    // each row must be.
    let mut texts: Vec<Vec<Option<LaidBody>>> = Vec::new();
    let mut heights: Vec<f64> = Vec::new();
    for row in &table.rows {
        let mut row_texts = Vec::with_capacity(row.cells.len());
        let mut height = row.height as f64 * px_per_emu;
        for (c, cell) in row.cells.iter().enumerate().take(cols) {
            let laid = match (&cell.text, cell.merged) {
                (Some(body), false) => {
                    let (out, used) =
                        lay_out_body(shaper, body, width_of(c, cell.span.0), px_per_emu);
                    if cell.span.1 <= 1 {
                        let insets = (body.insets[1] + body.insets[3]) as f64 * px_per_emu;
                        height = height.max(used + insets);
                    }
                    Some((out, used))
                }
                _ => None,
            };
            row_texts.push(laid);
        }
        texts.push(row_texts);
        heights.push(height);
    }
    let mut ys = vec![0.0];
    for height in &heights {
        ys.push(ys.last().copied().unwrap_or(0.0) + height);
    }
    let rows = table.rows.len();
    let mut out = Vec::new();
    for (r, (row, row_texts)) in table.rows.iter().zip(texts).enumerate() {
        for (c, (cell, laid)) in row.cells.iter().zip(row_texts).enumerate().take(cols) {
            if cell.merged {
                continue;
            }
            let x1 = xs[(c + cell.span.0.max(1) as usize).min(cols)];
            let y1 = ys[(r + cell.span.1.max(1) as usize).min(rows)];
            let rect = Rect::new(xs[c], ys[r], x1, y1);
            let texts = match (laid, &cell.text) {
                (Some((mut items, used)), Some(body)) => {
                    anchor(&mut items, body, rect.height(), used, px_per_emu);
                    items
                }
                _ => Vec::new(),
            };
            out.push(LaidCell {
                at: (r, c),
                rect,
                fill: cell.fill.clone(),
                diagonals: cell.diagonals,
                texts,
            });
        }
    }
    (out, xs, ys)
}

/// A rectangle through a transform, as a path for clipping.
fn transform_path(transform: Affine, rect: Rect) -> BezPath {
    transform * rect.to_path(0.1)
}

fn style(size: f32, bold: bool, italic: bool, underline: bool) -> TextStyle {
    TextStyle {
        family: Family::SystemUi,
        size: size.max(0.5),
        color: PAGE_TEXT,
        bold,
        italic,
        underline,
        strike: false,
        rise: 0.0,
    }
}

pub(crate) fn simple(
    shaper: &mut Shaper,
    text: &str,
    size: f32,
    color: Rgba8,
    scale: f32,
    align: Align,
) -> Paragraph {
    let language = aster_text::segment::guess_language(text, DEFAULT_LANGUAGE);
    shaper.lay_out(&Spec {
        text,
        base: TextStyle {
            family: Family::SystemUi,
            size,
            color,
            bold: false,
            italic: false,
            underline: false,
            strike: false,
            rise: 0.0,
        },
        spans: &[],
        language,
        width: None,
        scale,
        line_height: 1.25,
        align,
        rules: Rules::for_language(language),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use aster_slides::{Frame, Paragraph as SlideParagraph, Run, TextBody};

    fn text_shape(frame: Frame, role: Role, text: &str, size: f32) -> Shape {
        let mut shape = Shape::new(frame, Geometry::Rect, role);
        shape.text = Some(TextBody {
            paragraphs: vec![SlideParagraph {
                runs: vec![Run::new(text, size)],
                bullet: Some("•".to_owned()),
                ..SlideParagraph::default()
            }],
            ..TextBody::default()
        });
        shape
    }

    fn presentation(count: usize) -> Arc<Presentation> {
        let slides = (0..count)
            .map(|n| {
                let mut ellipse = Shape::new(
                    Frame::new(6_000_000, 3_000_000, 2_000_000, 1_000_000),
                    Geometry::Ellipse,
                    Role::Shape,
                );
                ellipse.line = Some(Outline::new([0x20, 0x20, 0x20, 0xff], 12_700));
                ellipse.rotation = 30.0;
                let picture = Shape::new(
                    Frame::new(500_000, 4_000_000, 1_000_000, 1_000_000),
                    Geometry::Rect,
                    Role::Picture,
                );
                Slide {
                    shapes: vec![
                        text_shape(
                            Frame::new(500_000, 300_000, 11_000_000, 1_200_000),
                            Role::Title,
                            &format!("第{}页 スライド", n + 1),
                            40.0,
                        ),
                        ellipse,
                        picture,
                    ],
                    hidden: n == 1,
                    ..Slide::default()
                }
            })
            .collect();
        Arc::new(Presentation {
            size: aster_slides::DEFAULT_SIZE,
            slides,
            ..Presentation::default()
        })
    }

    #[test]
    fn draws_slides_and_thumbnails() {
        let mut view = SlideView::new(presentation(40));
        view.resize(1600, 1000, 2.0);
        let pixels = view.render().data_as_u8_slice().to_vec();
        assert!(
            pixels
                .chunks(4)
                .any(|p| p == [0x1f, 0x1f, 0x1f, 0xff] || p[0] < 0x40)
        );
        assert!(!view.needs_render());
        assert!(view.next_slide());
        assert!(view.needs_render());
        view.render();
        assert_eq!(view.text(), "第2页 スライド");
    }

    #[test]
    fn navigation_keeps_the_thumbnail_in_view() {
        let mut view = SlideView::new(presentation(40));
        view.resize(1600, 1000, 2.0);
        assert!(!view.previous_slide());
        assert!(view.last_slide());
        assert_eq!(view.current(), 39);
        let (offset, max) = view.scroll_range();
        assert!(offset > 0.0 && (offset - max).abs() < 1.0);
        assert!(view.go_to(0));
        assert_eq!(view.scroll_range().0, 0.0);
        // A click on the second thumbnail.
        let pitch = view.thumb_pitch();
        assert!(view.press(100.0, THUMB_GAP * 2.0 + pitch * 1.5, false, 1));
        view.release();
        assert_eq!(view.current(), 1);
        // A click on the slide takes the keyboard from the thumbnails; on an
        // empty spot it changes nothing more.
        assert!(view.press(1500.0, 950.0, false, 1));
        assert!(!view.press(1500.0, 950.0, false, 1));
        // The wheel over the slide turns pages once it has moved enough.
        assert!(!view.wheel(1500.0, 50.0));
        assert!(view.wheel(1500.0, 200.0));
        assert_eq!(view.current(), 2);
        // Over the strip it scrolls the strip.
        assert!(view.wheel(10.0, 300.0));
    }

    #[test]
    fn an_empty_presentation_and_a_narrow_window() {
        let mut view = SlideView::new(Arc::new(Presentation::default()));
        view.resize(300, 200, 1.0);
        view.render();
        assert!(!view.next_slide());
        assert!(!view.press(10.0, 10.0, false, 1));
        assert_eq!(view.text(), "");
        let mut view = SlideView::new(presentation(3));
        // Narrower than the strip needs: only the slide.
        view.resize(400, 300, 1.0);
        assert!(!view.shows_strip());
        view.render();
        view.resize(1, 1, 3.0);
        view.render();
    }

    fn pixel(view: &mut SlideView, x: f64, y: f64) -> [u8; 4] {
        let width = usize::from(view.size().0);
        let pixmap = view.render();
        let data = pixmap.data_as_u8_slice();
        let at = (y as usize * width + x as usize) * 4;
        [data[at], data[at + 1], data[at + 2], data[at + 3]]
    }

    fn png(rgba: [u8; 4], width: u16, height: u16) -> Arc<[u8]> {
        let mut pixmap = Pixmap::new(width, height);
        for pixel in pixmap.data_mut() {
            *pixel = vello_cpu::peniko::color::PremulRgba8 {
                r: rgba[0],
                g: rgba[1],
                b: rgba[2],
                a: rgba[3],
            };
        }
        Arc::from(pixmap.into_png().unwrap())
    }

    /// Where a point of the slide (EMU) is on screen.
    fn on_page(view: &SlideView, x: i64, y: i64) -> (f64, f64) {
        let page = view.page_rect();
        let per = page.width() / view.presentation.size.0 as f64;
        (page.x0 + x as f64 * per, page.y0 + y as f64 * per)
    }

    #[test]
    fn backgrounds_fills_pictures_and_tables_are_drawn() {
        use aster_slides::{Picture, TableCell, TableRow};

        let mut card = Shape::new(
            Frame::new(1_000_000, 1_000_000, 2_000_000, 1_000_000),
            Geometry::Rect,
            Role::Shape,
        );
        card.fill = Some(Fill::Solid([0x10, 0x80, 0x40, 0xff]));
        let mut photo = Shape::new(
            Frame::new(4_000_000, 1_000_000, 2_000_000, 1_000_000),
            Geometry::Rect,
            Role::Picture,
        );
        // A one-colour picture with its left quarter cropped off still
        // fills the frame.
        photo.picture = Some(Picture {
            image: png([0, 0, 0xff, 0xff], 8, 4),
            crop: [0.25, 0.0, 0.0, 0.0],
        });
        let mut broken = Shape::new(
            Frame::new(7_000_000, 1_000_000, 2_000_000, 1_000_000),
            Geometry::Rect,
            Role::Picture,
        );
        broken.picture = Some(Picture {
            image: Arc::from(&b"not a picture"[..]),
            crop: [0.0; 4],
        });
        let mut table = Shape::new(
            Frame::new(1_000_000, 3_000_000, 4_000_000, 1_000_000),
            Geometry::Rect,
            Role::Table,
        );
        let cell = |fill: [u8; 4], text: &str| TableCell {
            fill: Some(Fill::Solid(fill)),
            text: Some(TextBody {
                paragraphs: vec![SlideParagraph {
                    runs: vec![Run {
                        color: Some([0xff, 0xff, 0xff, 0xff]),
                        ..Run::new(text, 14.0)
                    }],
                    ..SlideParagraph::default()
                }],
                ..TextBody::default()
            }),
            borders: [Some(Outline::new([0, 0, 0, 0xff], 12_700)); 4],
            ..TableCell::default()
        };
        table.table = Some(Table {
            columns: vec![2_000_000, 2_000_000],
            rows: vec![TableRow {
                height: 500_000,
                cells: vec![
                    cell([0xC0, 0x20, 0x20, 0xff], "表"),
                    cell([0x20, 0x20, 0xC0, 0xff], "表"),
                ],
                ..TableRow::default()
            }],
            ..Table::default()
        });
        let slide = Slide {
            shapes: vec![card, photo, broken, table],
            background: Some(Fill::Solid([0x30, 0x30, 0x30, 0xff])),
            notes: Some("メモ".into()),
            ..Slide::default()
        };
        let mut view = SlideView::new(Arc::new(Presentation {
            size: aster_slides::DEFAULT_SIZE,
            slides: vec![slide],
            ..Presentation::default()
        }));
        view.resize(1600, 1000, 1.0);
        let (x, y) = on_page(&view, 100_000, 6_000_000);
        assert_eq!(pixel(&mut view, x, y), [0x30, 0x30, 0x30, 0xff]);
        let (x, y) = on_page(&view, 2_000_000, 1_500_000);
        assert_eq!(pixel(&mut view, x, y), [0x10, 0x80, 0x40, 0xff]);
        let (x, y) = on_page(&view, 4_200_000, 1_500_000);
        assert_eq!(pixel(&mut view, x, y), [0, 0, 0xff, 0xff]);
        // A picture that cannot be decoded is a light box.
        let (x, y) = on_page(&view, 7_100_000, 1_100_000);
        assert_eq!(pixel(&mut view, x, y), PAGE_BOX);
        // Each table cell in its own fill, away from its text.
        let (x, y) = on_page(&view, 1_050_000, 3_450_000);
        assert_eq!(pixel(&mut view, x, y), [0xC0, 0x20, 0x20, 0xff]);
        let (x, y) = on_page(&view, 3_050_000, 3_450_000);
        assert_eq!(pixel(&mut view, x, y), [0x20, 0x20, 0xC0, 0xff]);
        // The thumbnail is drawn the same way, smaller.
        assert!(view.shows_strip());
    }

    #[test]
    fn a_gradient_background_runs_from_its_first_colour_to_its_last() {
        let slide = Slide {
            background: Some(Fill::linear(
                vec![(0.0, [0xff, 0, 0, 0xff]), (1.0, [0, 0, 0xff, 0xff])],
                0.0,
            )),
            ..Slide::default()
        };
        let mut view = SlideView::new(Arc::new(Presentation {
            size: aster_slides::DEFAULT_SIZE,
            slides: vec![slide],
            ..Presentation::default()
        }));
        view.resize(1600, 1000, 1.0);
        let (x, y) = on_page(&view, 50_000, 3_000_000);
        let left = pixel(&mut view, x, y);
        let (x, y) = on_page(&view, 12_100_000, 3_000_000);
        let right = pixel(&mut view, x, y);
        assert!(left[0] > 0xF0 && left[2] < 0x10, "{left:?}");
        assert!(right[2] > 0xF0 && right[0] < 0x10, "{right:?}");
    }
    #[test]
    fn a_chart_is_drawn_and_one_without_a_model_keeps_its_box() {
        use aster_sheets::chart::Chart;
        use aster_sheets::chartex::{ExChart, ExKind, ExSeries};

        let red = [0xe0, 0x20, 0x20, 0xff];
        let mut ex = ExChart::new(ExKind::Funnel);
        ex.series.push(ExSeries {
            levels: vec![vec![Some("Visits".to_owned())]],
            values: vec![10.0],
            ..ExSeries::default()
        });
        let chart = Chart {
            palette: vec![red],
            ex: Some(Arc::new(ex)),
            ..Chart::default()
        };
        let mut drawn = Shape::new(
            Frame::new(1_000_000, 1_000_000, 4_000_000, 3_000_000),
            Geometry::Rect,
            Role::Chart,
        );
        drawn.chart = Some(Arc::new(chart));
        let boxed = Shape::new(
            Frame::new(6_000_000, 1_000_000, 4_000_000, 3_000_000),
            Geometry::Rect,
            Role::Chart,
        );
        let mut view = SlideView::new(Arc::new(Presentation {
            size: aster_slides::DEFAULT_SIZE,
            slides: vec![Slide {
                shapes: vec![drawn, boxed],
                ..Slide::default()
            }],
            ..Presentation::default()
        }));
        view.resize(1600, 1000, 1.0);
        // Most of the drawn chart's frame is the funnel's bar.
        let mut reds = 0;
        for i in 0..20 {
            for j in 0..20 {
                let (x, y) = on_page(&view, 1_200_000 + i * 190_000, 1_200_000 + j * 130_000);
                let p = pixel(&mut view, x, y);
                if p[0] > 0xd0 && p[1] < 0x40 && p[2] < 0x40 {
                    reds += 1;
                }
            }
        }
        assert!(reds > 100, "{reds}");
        // The other keeps the grey box with its name.
        let (x, y) = on_page(&view, 6_100_000, 1_100_000);
        assert_eq!(pixel(&mut view, x, y)[..3], PAGE_BOX[..3]);
    }
}
