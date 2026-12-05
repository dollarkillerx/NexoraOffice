//! A PDF on screen: its pages one under the other, scrolled continuously,
//! with an optional strip of page thumbnails on the left. Read-only.
//!
//! The view does not render pages itself. It says which pages it needs and at
//! what scale ([`PdfView::wanted`]); a worker renders them and hands the
//! pixels back ([`PdfView::insert`]). Until a page arrives its place is a
//! blank page; while a page at a new zoom is on its way, the old rendering is
//! drawn stretched. Only pages near the window are kept.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use aster_text::{Align, Paragraph, Shaper};
use vello_cpu::kurbo::{Affine, Rect, Shape as _, Stroke};
use vello_cpu::peniko::color::PremulRgba8;
use vello_cpu::peniko::{Color, Fill as FillRule};
use vello_cpu::{Glyph, Pixmap, RenderContext, Resources};

use crate::picture::draw_image;
use crate::preview::draw_text;
use crate::slide_view::simple;
use crate::text_surface::{HAN_FALLBACK_FAMILIES, Rgba8};

/// Width of the thumbnail strip and of a thumbnail, logical pixels.
const STRIP_WIDTH: f64 = 196.0;
const THUMB_WIDTH: f64 = 132.0;
const THUMB_GAP: f64 = 28.0;
/// Below this window width the strip is not shown.
const STRIP_MIN_WINDOW: f64 = 560.0;
/// Around and between pages, logical pixels.
const MARGIN: f64 = 24.0;
const GAP: f64 = 16.0;
/// Zoom steps, in percent.
pub(crate) const ZOOM_STEPS: [f32; 15] = [
    10.0, 25.0, 33.0, 50.0, 67.0, 75.0, 90.0, 100.0, 125.0, 150.0, 200.0, 300.0, 400.0, 600.0,
    800.0,
];
pub const ZOOM_MIN: f32 = 10.0;
pub const ZOOM_MAX: f32 = 800.0;
/// Pages kept rendered beyond those on screen, before and after.
const KEEP_AROUND: usize = 1;
const THUMBS_AROUND: usize = 12;
/// How far a rendering's scale may differ from the wanted one and still be
/// used as it is.
const SCALE_TOLERANCE: f32 = 0.02;
/// Most bytes of rendered pixels a view holds, main pages and thumbnails
/// together.
pub const PIXEL_BUDGET: usize = 256 << 20;
/// Page sizes are clamped to this range, in points (PDF viewers allow at most
/// 14 400, 200 inches), so layout stays finite whatever the file claims.
const PAGE_MIN: f32 = 1.0;
const PAGE_MAX: f32 = 14_400.0;
/// Scroll by this much (logical pixels) when the arrow keys are used.
pub const LINE_STEP: f64 = 48.0;
/// Most bytes of text layers a view holds (characters and boxes).
pub const TEXT_BUDGET: usize = 64 << 20;
/// Most bytes of text `selected_text` returns.
pub const SELECTION_MAX: usize = 1 << 20;
/// Search hits kept, and boxes kept per hit.
pub const MAX_HITS: usize = 10_000;
pub const MAX_HIT_BOXES: usize = 256;

fn color(rgba: Rgba8) -> Color {
    Color::from_rgba8(rgba[0], rgba[1], rgba[2], rgba[3])
}

/// How large pages are drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zoom {
    /// The widest page fills the width of the window.
    FitWidth,
    /// The largest page fits in the window whole.
    FitPage,
    /// Percent of actual size (100 % = one point per logical pixel).
    Percent(f32),
}

/// Colours around the pages.
#[derive(Clone, Debug, PartialEq)]
pub struct PdfStyle {
    pub background: Rgba8,
    pub strip: Rgba8,
    pub hairline: Rgba8,
    pub secondary: Rgba8,
    pub accent: Rgba8,
    /// Selected text (translucent, drawn over the page).
    pub selection: Rgba8,
    /// Search hits, and the current one.
    pub hit: Rgba8,
    pub current_hit: Rgba8,
}

impl Default for PdfStyle {
    fn default() -> Self {
        Self {
            background: [0xe9, 0xe9, 0xe9, 0xff],
            strip: [0xfa, 0xfa, 0xfa, 0xff],
            hairline: [0xd0, 0xd0, 0xd0, 0xff],
            secondary: [0x6b, 0x6b, 0x6b, 0xff],
            accent: [0x7c, 0x5c, 0xe0, 0xff],
            selection: [0x7c, 0x5c, 0xe0, 0x59],
            hit: [0xff, 0xeb, 0x3b, 0x80],
            current_hit: [0xff, 0x8c, 0x00, 0xa6],
        }
    }
}

/// A page size from the file made safe: finite and within a sane range.
fn clamp_page(points: f32) -> f32 {
    if points.is_nan() {
        PAGE_MIN
    } else {
        points.clamp(PAGE_MIN, PAGE_MAX)
    }
}

/// The text of one page, with where each character is: points from the
/// page's top-left corner as shown, in the page's real size.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextLayer {
    pub text: String,
    /// One entry per `char` of `text`: left, top, right, bottom; `None` for
    /// separators the reader inserted (' ' or '\n').
    pub boxes: Vec<Option<[f32; 4]>>,
}

/// One search hit: where it is on a page (a hit that wraps has several boxes).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FindMark {
    pub page: usize,
    pub boxes: Vec<[f32; 4]>,
}

/// A character: page and index in the page's text.
type Pos = (usize, usize);

struct TextPage {
    chars: Vec<char>,
    boxes: Vec<Option<[f32; 4]>>,
    used: u64,
    any: bool,
    /// Which arrival of the layer this is (for the cached marks).
    id: u64,
}

impl TextPage {
    fn bytes(&self) -> usize {
        self.chars.len() * std::mem::size_of::<char>()
            + self.boxes.len() * std::mem::size_of::<Option<[f32; 4]>>()
    }
}

/// What a press started: the characters it covers and the unit (1 character,
/// 2 word, 3 line) a drag extends by.
#[derive(Clone, Copy)]
struct Anchor {
    start: Pos,
    end: Pos,
    unit: u8,
}

/// Distance class and distance from a point to a box (all in points).
fn box_distance(b: &[f32; 4], x: f64, y: f64) -> (u8, f64) {
    let (l, t, r, bt) = (
        f64::from(b[0]),
        f64::from(b[1]),
        f64::from(b[2]),
        f64::from(b[3]),
    );
    let dx = (l - x).max(x - r).max(0.0);
    let dy = (t - y).max(y - bt).max(0.0);
    if dx == 0.0 && dy == 0.0 {
        (0, (x - (l + r) / 2.0).abs())
    } else if dy == 0.0 {
        (1, dx)
    } else {
        (2, dx * dx + dy * dy)
    }
}

/// Most cells of one coverage mask, and most cells along one side.
const MASK_CELLS: f64 = 1_048_576.0;
const MASK_SIDE: f64 = 8192.0;

/// What a coverage mask was built from: when it still equals what is wanted
/// the mask is drawn again as it is.
#[derive(Clone, Copy, PartialEq)]
struct MaskKey {
    /// The text layer (or the search hits) the boxes came from.
    source: u64,
    /// Which characters (selection) or which hit (current hit).
    extra: (usize, usize),
    size: (u16, u16),
    paint: Rgba8,
}

/// The marks of one kind on one page as a translucent picture, one cell or
/// more per device pixel (fewer on very large pages): drawing it costs the
/// same however many boxes made it.
struct Mask {
    key: MaskKey,
    pixmap: Option<Arc<Pixmap>>,
}

/// Size of the mask of a page that is `rw` by `rh` device pixels.
fn mask_size(rw: f64, rh: f64) -> (u16, u16) {
    let rw = rw.max(1.0);
    let rh = rh.max(1.0);
    let f = (MASK_CELLS / (rw * rh))
        .sqrt()
        .min(MASK_SIDE / rw.max(rh))
        .min(1.0);
    (
        (rw * f).round().max(1.0) as u16,
        (rh * f).round().max(1.0) as u16,
    )
}

/// The union of `boxes` (points from the page's corner, `k` device pixels
/// per point, as `Rect`s of the cell grid scaled by `fx`, `fy`) as a
/// translucent picture of `paint`. Work is O(boxes + cells): every box is
/// four additions to a difference grid, however large it is.
fn build_mask(
    boxes: impl Iterator<Item = [f32; 4]>,
    k: (f64, f64),
    size: (u16, u16),
    paint: Rgba8,
) -> Option<Arc<Pixmap>> {
    let (mw, mh) = (usize::from(size.0), usize::from(size.1));
    let stride = mw + 1;
    let mut grid = vec![0_i32; stride * (mh + 1)];
    let mut any = false;
    for b in boxes {
        if !(b[2] > b[0] && b[3] > b[1]) {
            continue;
        }
        let cell =
            |v: f32, k: f64, max: usize| (f64::from(v) * k).round().clamp(0.0, max as f64) as usize;
        let (x0, y0) = (cell(b[0], k.0, mw), cell(b[1], k.1, mh));
        let (mut x1, mut y1) = (cell(b[2], k.0, mw), cell(b[3], k.1, mh));
        // A box thinner than a cell still shows.
        if x1 <= x0 && x0 < mw {
            x1 = x0 + 1;
        }
        if y1 <= y0 && y0 < mh {
            y1 = y0 + 1;
        }
        if x0 >= x1 || y0 >= y1 {
            continue;
        }
        any = true;
        grid[y0 * stride + x0] = grid[y0 * stride + x0].wrapping_add(1);
        grid[y0 * stride + x1] = grid[y0 * stride + x1].wrapping_sub(1);
        grid[y1 * stride + x0] = grid[y1 * stride + x0].wrapping_sub(1);
        grid[y1 * stride + x1] = grid[y1 * stride + x1].wrapping_add(1);
    }
    if !any {
        return None;
    }
    let a = u32::from(paint[3]);
    let premul = |c: u8| (u32::from(c) * a / 255) as u8;
    let on = PremulRgba8 {
        r: premul(paint[0]),
        g: premul(paint[1]),
        b: premul(paint[2]),
        a: paint[3],
    };
    let off = PremulRgba8 {
        r: 0,
        g: 0,
        b: 0,
        a: 0,
    };
    let mut pixels = Vec::with_capacity(mw * mh);
    // Running sums: `above[x]` is the count of the row above.
    let mut above = vec![0_i32; mw];
    for y in 0..mh {
        let mut left = 0_i32;
        for (x, up) in above.iter_mut().enumerate() {
            left = left.wrapping_add(grid[y * stride + x]);
            *up = up.wrapping_add(left);
            pixels.push(if *up > 0 { on } else { off });
        }
    }
    Some(Arc::new(Pixmap::from_parts_with_opacity(
        pixels, size.0, size.1, true,
    )))
}

/// A rendering of a page, and the scale (pixels per point) it was made at.
#[derive(Clone)]
struct Shot {
    scale: f32,
    pixmap: Arc<Pixmap>,
    /// When it was last drawn (or arrived): `PdfView::clock`.
    used: u64,
}

impl Shot {
    fn bytes(&self) -> usize {
        usize::from(self.pixmap.width()) * usize::from(self.pixmap.height()) * 4
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Drawn {
    scroll: (f64, f64),
    strip_scroll: f64,
    size: (u16, u16),
    scale: f32,
    zoom: Zoom,
    strip: bool,
    current: usize,
    version: u64,
}

/// The state of the view under which a page found no room.
#[derive(Clone, Debug, PartialEq)]
struct Pressure {
    visible: std::ops::Range<usize>,
    bytes: usize,
    scale: u32,
}

impl Pressure {
    /// Whether a page that found no room under `self` still finds none under
    /// `now`: same pages on screen at the same scale, and they hold no less
    /// than before (more pixels on screen only leave less room).
    fn still_holds(&self, now: &Pressure) -> bool {
        self.visible == now.visible && self.scale == now.scale && now.bytes >= self.bytes
    }
}

pub struct PdfView {
    /// Page sizes in points, as shown.
    pages: Vec<(f32, f32)>,
    /// Per page: how much smaller the laid-out size is than the real one
    /// (1 unless the size was clamped). The worker renders the real page, so
    /// the scale it is sent is the layout scale times this.
    factors: Vec<f32>,
    /// Top of each page in layout units (points at zoom 1), and the total.
    tops: Vec<f64>,
    zoom: Zoom,
    /// Physical pixels.
    scroll_x: f64,
    scroll_y: f64,
    strip_scroll: f64,
    strip: bool,
    width: u16,
    height: u16,
    scale: f32,
    style: PdfStyle,
    shots: HashMap<usize, Shot>,
    thumbs: HashMap<usize, Shot>,
    failed: HashSet<usize>,
    /// Bumped on every arrival and drawing, to find what was drawn least
    /// recently.
    clock: u64,
    budget: usize,
    /// Pages next to the visible ones that found no room (when they arrived,
    /// or when they were dropped to make room for another): not asked for
    /// again until what is visible, the zoom or the bytes the visible pages
    /// hold change. Bounded by the page count.
    declined: HashMap<usize, Pressure>,
    /// The pixels were given up (background tab): the drawing buffers are
    /// made again at the next frame.
    released: bool,
    shaper: Shaper,
    numbers: HashMap<(usize, bool), Arc<Paragraph>>,
    ctx: RenderContext,
    pixmap: Pixmap,
    resources: Resources,
    glyphs: Vec<Glyph>,
    drawn: Option<Drawn>,
    /// Bumped whenever a page arrives, so the next frame is drawn.
    version: u64,
    text: HashMap<usize, TextPage>,
    text_budget: usize,
    /// Pages whose layer was refused: not asked for again.
    text_refused: HashSet<usize>,
    anchor: Option<Anchor>,
    /// The selected characters, first to last, both included.
    sel: Option<(Pos, Pos)>,
    finds: Vec<FindMark>,
    /// Per page: indexes into `finds`.
    find_pages: HashMap<usize, Vec<usize>>,
    current_hit: Option<usize>,
    /// Bumped whenever the hits change.
    finds_id: u64,
    /// Bumped on every layer that arrives.
    text_ids: u64,
    /// Per page and kind (0 hits, 1 current hit, 2 selection).
    masks: HashMap<(usize, u8), Mask>,
}

impl PdfView {
    /// A view of pages of these sizes (points, as shown).
    pub fn new(pages: Vec<(f32, f32)>) -> Self {
        let mut shaper = Shaper::new();
        shaper.set_han_fallbacks(&HAN_FALLBACK_FAMILIES);
        let factors: Vec<f32> = pages
            .iter()
            .map(|&(w, h)| {
                let factor = (clamp_page(w) / w).min(clamp_page(h) / h);
                if factor.is_finite() && factor > 0.0 {
                    factor
                } else {
                    1.0
                }
            })
            .collect();
        let pages: Vec<(f32, f32)> = pages
            .into_iter()
            .map(|(w, h)| (clamp_page(w), clamp_page(h)))
            .collect();
        let mut view = Self {
            pages,
            factors,
            tops: Vec::new(),
            zoom: Zoom::FitWidth,
            scroll_x: 0.0,
            scroll_y: 0.0,
            strip_scroll: 0.0,
            strip: true,
            width: 0,
            height: 0,
            scale: 1.0,
            style: PdfStyle::default(),
            shots: HashMap::new(),
            thumbs: HashMap::new(),
            failed: HashSet::new(),
            clock: 0,
            budget: PIXEL_BUDGET,
            declined: HashMap::new(),
            released: false,
            shaper,
            numbers: HashMap::new(),
            ctx: crate::render_context(1, 1),
            pixmap: Pixmap::new(1, 1),
            resources: Resources::new(),
            glyphs: Vec::new(),
            drawn: None,
            version: 0,
            text: HashMap::new(),
            text_budget: TEXT_BUDGET,
            text_refused: HashSet::new(),
            anchor: None,
            sel: None,
            finds: Vec::new(),
            find_pages: HashMap::new(),
            current_hit: None,
            finds_id: 0,
            text_ids: 0,
            masks: HashMap::new(),
        };
        view.lay_out();
        view
    }

    /// Bytes of rendered pixels held now (a picture shared by a main page and
    /// a thumbnail is counted once).
    pub fn pixel_bytes(&self) -> usize {
        Self::unique_bytes(self.shots.values().chain(self.thumbs.values()))
    }

    /// Bytes of what is on screen now: main pages in the window and
    /// thumbnails in the strip.
    pub fn visible_bytes(&self) -> usize {
        let pages = self.visible();
        let thumbs = if self.shows_strip() {
            self.visible_thumbs()
        } else {
            0..0
        };
        let main = self.shots.iter().filter(|(p, _)| pages.contains(p));
        let strip = self.thumbs.iter().filter(|(p, _)| thumbs.contains(p));
        Self::unique_bytes(main.chain(strip).map(|(_, shot)| shot))
    }

    fn unique_bytes<'a>(shots: impl Iterator<Item = &'a Shot>) -> usize {
        let mut seen: Vec<*const Pixmap> = Vec::new();
        let mut total = 0;
        for shot in shots {
            let at = Arc::as_ptr(&shot.pixmap);
            if !seen.contains(&at) {
                seen.push(at);
                total += shot.bytes();
            }
        }
        total
    }

    /// Change the byte budget for rendered pixels.
    pub fn set_pixel_budget(&mut self, bytes: usize) {
        self.budget = bytes;
        self.enforce_budget();
    }

    /// Let go of every rendering and of the drawing buffers (a tab in the
    /// background). Pages are asked for again when the view is shown.
    pub fn drop_pixels(&mut self) {
        self.shots.clear();
        self.thumbs.clear();
        self.text.clear();
        self.numbers.clear();
        self.ctx = crate::render_context(1, 1);
        self.pixmap = Pixmap::new(1, 1);
        self.released = true;
        self.declined.clear();
        self.drawn = None;
        self.version += 1;
    }

    /// Drop the least recently drawn renderings until the budget holds. What
    /// is on screen stays, even if it alone is over the budget (a page is at
    /// most 16 Mpx, and few pages are on screen at once).
    fn pressure(&self) -> Pressure {
        Pressure {
            visible: self.visible(),
            bytes: self.visible_bytes(),
            scale: (self.pixels_per_point() as f32).to_bits(),
        }
    }

    fn enforce_budget(&mut self) {
        let pages = self.visible();
        let pressure = self.pressure();
        let around = pages.start.saturating_sub(1)..(pages.end + 1).min(self.count());
        let strip = if self.shows_strip() {
            self.visible_thumbs()
        } else {
            0..0
        };
        while self.pixel_bytes() > self.budget {
            let oldest = self
                .shots
                .iter()
                .filter(|(page, _)| !pages.contains(page))
                .map(|(page, shot)| (shot.used, false, *page))
                .chain(
                    self.thumbs
                        .iter()
                        .filter(|(page, _)| !strip.contains(page))
                        .map(|(page, shot)| (shot.used, true, *page)),
                )
                .min();
            match oldest {
                Some((_, false, page)) => {
                    // Dropped for lack of room: asking again would only
                    // push another page out, round after round.
                    if around.contains(&page) {
                        self.declined.insert(page, pressure.clone());
                    }
                    self.shots.remove(&page)
                }
                Some((_, true, page)) => self.thumbs.remove(&page),
                None => break,
            };
        }
    }

    fn lay_out(&mut self) {
        let mut top = 0.0;
        self.tops = self
            .pages
            .iter()
            .map(|(_, h)| {
                let at = top;
                top += f64::from(*h);
                at
            })
            .collect();
        self.tops.push(top);
    }

    pub fn count(&self) -> usize {
        self.pages.len()
    }

    /// The text on the pages: not read yet, so empty.
    pub fn text(&self) -> String {
        String::new()
    }

    // ---- Text: layers, selection, search hits ----

    /// Change the byte budget for text layers.
    pub fn set_text_budget(&mut self, bytes: usize) {
        self.text_budget = bytes;
        self.enforce_text_budget();
    }

    /// Bytes of text layers held now.
    pub fn text_bytes(&self) -> usize {
        self.text.values().map(TextPage::bytes).sum()
    }

    /// The text of a page arrives. Refused (false) for a page that does not
    /// exist, a layer with other than one box per character, or one larger
    /// than the budget by itself.
    pub fn set_text(&mut self, page: usize, layer: TextLayer) -> bool {
        if page >= self.count() {
            return false;
        }
        let chars: Vec<char> = layer.text.chars().collect();
        if chars.len() != layer.boxes.len() {
            self.text_refused.insert(page);
            return false;
        }
        let boxes: Vec<Option<[f32; 4]>> = layer
            .boxes
            .into_iter()
            .map(|b| b.filter(|b| b.iter().all(|v| v.is_finite())))
            .collect();
        self.clock += 1;
        let any = boxes.iter().any(Option::is_some);
        self.text_ids += 1;
        let entry = TextPage {
            chars,
            boxes,
            used: self.clock,
            any,
            id: self.text_ids,
        };
        if entry.bytes() > self.text_budget {
            self.text_refused.insert(page);
            return false;
        }
        self.text_refused.remove(&page);
        self.text.insert(page, entry);
        self.enforce_text_budget();
        self.version += 1;
        true
    }

    /// Drop the least recently used layers until the budget holds, except
    /// those on or next to the screen and at the ends of the selection.
    fn enforce_text_budget(&mut self) {
        let visible = self.visible();
        let around = visible.start.saturating_sub(1)..(visible.end + 1).min(self.count());
        let mut keep: Vec<usize> = Vec::new();
        if let Some((a, b)) = self.sel {
            keep.extend([a.0, b.0]);
        }
        if let Some(a) = self.anchor {
            keep.extend([a.start.0, a.end.0]);
        }
        while self.text_bytes() > self.text_budget {
            let oldest = self
                .text
                .iter()
                .filter(|(p, _)| !around.contains(p) && !keep.contains(p))
                .map(|(p, l)| (l.used, *p))
                .min();
            match oldest {
                Some((_, page)) => self.text.remove(&page),
                None => break,
            };
        }
    }

    /// Pages whose text to read, nearest the current page first: those on
    /// screen and one either side that have no layer yet.
    pub fn wanted_text(&self) -> Vec<usize> {
        if self.count() == 0 || self.width == 0 {
            return Vec::new();
        }
        let visible = self.visible();
        let around = visible.start.saturating_sub(1)..(visible.end + 1).min(self.count());
        let current = self.current();
        let mut pages: Vec<usize> = around
            .filter(|p| !self.text.contains_key(p) && !self.text_refused.contains(p))
            .collect();
        pages.sort_by_key(|p| p.abs_diff(current));
        pages
    }

    /// `None` until the page's layer arrives; then whether it has any
    /// characters (`Some(false)` for a scanned page).
    pub fn text_state(&self, page: usize) -> Option<bool> {
        self.text.get(&page).map(|l| l.any)
    }

    /// Physical pixels per real point of a page (layout scale times the clamp factor).
    fn text_scale(&self, page: usize) -> f64 {
        self.pixels_per_point() * f64::from(self.factors[page])
    }

    /// The page under a point and the point in that page's real points; none
    /// on the strip.
    fn text_point(&self, x: f64, y: f64) -> Option<(usize, f64, f64)> {
        if self.count() == 0 || x < self.strip_width() || !x.is_finite() || !y.is_finite() {
            return None;
        }
        let page = self.page_at(y + self.scroll_y);
        let rect = self.page_rect(page);
        let k = self.text_scale(page);
        Some((page, (x - rect.x0) / k, (y - rect.y0) / k))
    }

    fn nearest_char(&self, page: usize, px: f64, py: f64) -> Option<usize> {
        let layer = self.text.get(&page)?;
        let mut best: Option<((u8, f64), usize)> = None;
        for (i, b) in layer.boxes.iter().enumerate() {
            let Some(b) = b else { continue };
            let key = box_distance(b, px, py);
            if best.is_none_or(|(k, _)| key.0 < k.0 || (key.0 == k.0 && key.1 < k.1)) {
                best = Some((key, i));
            }
        }
        best.map(|(_, i)| i)
    }

    /// Whether the point is on a character (for an I-beam cursor).
    pub fn is_over_text(&self, x: f64, y: f64) -> bool {
        let Some((page, px, py)) = self.text_point(x, y) else {
            return false;
        };
        self.text.get(&page).is_some_and(|l| {
            l.boxes
                .iter()
                .flatten()
                .any(|b| box_distance(b, px, py).0 == 0)
        })
    }

    /// The characters a unit covers around `at`: itself, its word, its line.
    fn unit_range(&self, at: Pos, unit: u8) -> (Pos, Pos) {
        let Some(layer) = self.text.get(&at.0) else {
            return (at, at);
        };
        let chars = &layer.chars;
        if chars.is_empty() {
            return (at, at);
        }
        let i = at.1.min(chars.len() - 1);
        let (s, e) = match unit {
            2 if chars[i].is_alphanumeric() => {
                let s = chars[..i]
                    .iter()
                    .rposition(|c| !c.is_alphanumeric())
                    .map_or(0, |n| n + 1);
                let e = chars[i..]
                    .iter()
                    .position(|c| !c.is_alphanumeric())
                    .map_or(chars.len(), |n| i + n);
                (s, e - 1)
            }
            3 if chars[i] != '\n' => {
                let s = chars[..i]
                    .iter()
                    .rposition(|c| *c == '\n')
                    .map_or(0, |n| n + 1);
                let e = chars[i..]
                    .iter()
                    .position(|c| *c == '\n')
                    .map_or(chars.len(), |n| i + n);
                (s, e - 1)
            }
            _ => (i, i),
        };
        ((at.0, s), (at.0, e))
    }

    /// A press on the pages: 1 click starts a selection at the character
    /// nearest the point (the old selection goes), 2 selects the word, 3 the
    /// line. Returns whether the selection changed.
    pub fn press_text(&mut self, x: f64, y: f64, clicks: u8) -> bool {
        let Some((page, px, py)) = self.text_point(x, y) else {
            return false;
        };
        let before = self.sel;
        let Some(i) = self.nearest_char(page, px, py) else {
            self.anchor = None;
            self.sel = None;
            if before.is_some() {
                self.version += 1;
            }
            return before.is_some();
        };
        self.clock += 1;
        let clock = self.clock;
        if let Some(layer) = self.text.get_mut(&page) {
            layer.used = clock;
        }
        let unit = clicks.clamp(1, 3);
        let (start, end) = self.unit_range((page, i), unit);
        self.anchor = Some(Anchor { start, end, unit });
        self.sel = (unit > 1).then_some((start, end));
        if self.sel != before {
            self.version += 1;
        }
        self.sel != before
    }

    /// Extend the selection a press started to the character nearest the
    /// point, on any page. Returns whether it changed.
    pub fn drag_text(&mut self, x: f64, y: f64) -> bool {
        let Some(anchor) = self.anchor else {
            return false;
        };
        let Some((page, px, py)) = self.text_point(x, y) else {
            return false;
        };
        let Some(i) = self.nearest_char(page, px, py) else {
            return false;
        };
        let (ts, te) = self.unit_range((page, i), anchor.unit);
        let (s, e) = if ts < anchor.start {
            (ts, anchor.end.max(te))
        } else {
            (anchor.start, te.max(anchor.end))
        };
        let new = (anchor.unit > 1 || s != e).then_some((s, e));
        if new == self.sel {
            return false;
        }
        self.sel = new;
        self.version += 1;
        true
    }

    /// Select all the text of the current page.
    pub fn select_all(&mut self) -> bool {
        let page = self.current();
        let Some(layer) = self.text.get(&page) else {
            return false;
        };
        if !layer.any {
            return false;
        }
        let new = Some(((page, 0), (page, layer.chars.len() - 1)));
        self.anchor = None;
        if new == self.sel {
            return false;
        }
        self.sel = new;
        self.version += 1;
        true
    }

    pub fn clear_selection(&mut self) {
        if self.sel.take().is_some() {
            self.version += 1;
        }
        self.anchor = None;
    }

    pub fn has_selection(&self) -> bool {
        self.sel.is_some()
    }

    /// The selected text, pages joined with a newline. Control characters
    /// other than newline are left out; at most `SELECTION_MAX` bytes.
    pub fn selected_text(&self) -> String {
        let Some((start, end)) = self.sel else {
            return String::new();
        };
        let mut pages: Vec<usize> = self
            .text
            .keys()
            .copied()
            .filter(|p| (start.0..=end.0).contains(p))
            .collect();
        pages.sort_unstable();
        let mut out = String::new();
        for page in pages {
            let layer = &self.text[&page];
            if layer.chars.is_empty() {
                continue;
            }
            let last = layer.chars.len() - 1;
            let lo = if page == start.0 { start.1 } else { 0 };
            let hi = if page == end.0 { end.1.min(last) } else { last };
            if lo > hi {
                continue;
            }
            let mut piece = String::new();
            for &c in &layer.chars[lo..=hi] {
                if !c.is_control() || c == '\n' {
                    piece.push(c);
                }
            }
            // No spaces before a line break or at the end of the piece.
            let piece = piece
                .split('\n')
                .map(|line| line.trim_end_matches(' '))
                .collect::<Vec<_>>()
                .join("\n");
            if piece.is_empty() {
                continue;
            }
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&piece);
            if out.len() >= SELECTION_MAX {
                break;
            }
        }
        if out.len() > SELECTION_MAX {
            let mut cut = SELECTION_MAX;
            while !out.is_char_boundary(cut) {
                cut -= 1;
            }
            out.truncate(cut);
        }
        out
    }

    /// Replace the search hits.
    pub fn set_find_hits(&mut self, hits: Vec<FindMark>) {
        self.finds.clear();
        self.find_pages.clear();
        self.current_hit = None;
        self.add_find_hits(hits);
        self.version += 1;
    }

    /// Add search hits (at most `MAX_HITS` are kept, `MAX_HIT_BOXES` boxes each).
    pub fn add_find_hits(&mut self, hits: Vec<FindMark>) {
        for mut hit in hits {
            if self.finds.len() >= MAX_HITS {
                break;
            }
            hit.boxes.retain(|b| b.iter().all(|v| v.is_finite()));
            hit.boxes.truncate(MAX_HIT_BOXES);
            self.find_pages
                .entry(hit.page)
                .or_default()
                .push(self.finds.len());
            self.finds.push(hit);
        }
        self.finds_id += 1;
        self.version += 1;
    }

    pub fn clear_find(&mut self) {
        if !self.finds.is_empty() || self.current_hit.is_some() {
            self.version += 1;
        }
        self.finds.clear();
        self.find_pages.clear();
        self.current_hit = None;
        self.finds_id += 1;
    }

    /// Number of search hits kept.
    pub fn hit_count(&self) -> usize {
        self.finds.len()
    }

    /// The hit drawn stronger (none when `index` is out of range).
    pub fn set_current_hit(&mut self, index: Option<usize>) {
        let index = index.filter(|i| *i < self.finds.len());
        if index != self.current_hit {
            self.current_hit = index;
            self.version += 1;
        }
    }

    pub fn current_hit(&self) -> Option<usize> {
        self.current_hit
    }

    /// Scroll so hit `index` is on screen (sideways too when zoomed). Returns
    /// whether the view moved; false also when there is no such hit.
    pub fn go_to_hit(&mut self, index: usize) -> bool {
        let Some(mark) = self.finds.get(index) else {
            return false;
        };
        let page = mark.page;
        let (Some(b), true) = (mark.boxes.first().copied(), page < self.count()) else {
            return false;
        };
        let k = self.text_scale(page);
        let rect = self.page_rect(page);
        let (left, right) = (rect.x0 + f64::from(b[0]) * k, rect.x0 + f64::from(b[2]) * k);
        let (top, bottom) = (rect.y0 + f64::from(b[1]) * k, rect.y0 + f64::from(b[3]) * k);
        let before = (self.scroll_x, self.scroll_y);
        let h = f64::from(self.height);
        let pad = h * 0.15;
        if top < pad || bottom > h - pad {
            self.scroll_y += (top + bottom) / 2.0 - h / 3.0;
        }
        let (cl, cw) = self.column();
        let pad = cw * 0.1;
        if left < cl + pad || right > cl + cw - pad {
            self.scroll_x += (left + right) / 2.0 - (cl + cw / 2.0);
        }
        self.clamp();
        self.reveal_thumb(self.current());
        (self.scroll_x, self.scroll_y) != before
    }

    /// Selection and search hits of one page, over the page's pixels: one
    /// translucent picture per kind, however many boxes there are.
    fn draw_marks(&mut self, index: usize, rect: Rect, style: &PdfStyle) {
        let size = mask_size(rect.width(), rect.height());
        let k = self.text_scale(index);
        let k = (
            k * f64::from(size.0) / rect.width().max(1.0),
            k * f64::from(size.1) / rect.height().max(1.0),
        );
        // The selected characters of this page, and which layer they are in.
        let mut selection = None;
        if let (Some((a, b)), Some(layer)) = (self.sel, self.text.get(&index))
            && (a.0..=b.0).contains(&index)
            && !layer.chars.is_empty()
        {
            let last = layer.chars.len() - 1;
            let lo = if index == a.0 { a.1 } else { 0 };
            let hi = if index == b.0 { b.1.min(last) } else { last };
            if lo <= hi {
                selection = Some((lo, hi, layer.id));
            }
        }
        let hits = self.find_pages.get(&index);
        for kind in 0..3_u8 {
            let (source, extra, paint) = match kind {
                0 if hits.is_some() => (self.finds_id, (usize::MAX, 0), style.hit),
                1 if hits.is_some() && self.current_hit.is_some() => (
                    self.finds_id,
                    (self.current_hit.unwrap_or(0), 1),
                    style.current_hit,
                ),
                2 if let Some((lo, hi, id)) = selection => (id, (lo, hi), style.selection),
                _ => {
                    self.masks.remove(&(index, kind));
                    continue;
                }
            };
            let key = MaskKey {
                source,
                extra,
                size,
                paint,
            };
            if self.masks.get(&(index, kind)).is_none_or(|m| m.key != key) {
                let pixmap = match kind {
                    2 => selection.and_then(|(lo, hi, _)| {
                        let layer = self.text.get(&index)?;
                        build_mask(
                            layer.boxes[lo..=hi].iter().flatten().copied(),
                            k,
                            size,
                            paint,
                        )
                    }),
                    _ => {
                        let current = self.current_hit;
                        let boxes = hits.into_iter().flatten().filter_map(|&n| {
                            ((Some(n) == current) == (kind == 1)).then_some(&self.finds[n])
                        });
                        build_mask(boxes.flat_map(|h| h.boxes.iter().copied()), k, size, paint)
                    }
                };
                self.masks.insert((index, kind), Mask { key, pixmap });
            }
            if let Some(pixmap) = self
                .masks
                .get(&(index, kind))
                .and_then(|m| m.pixmap.clone())
            {
                draw_image(&mut self.ctx, &pixmap, rect, None, Affine::IDENTITY);
            }
        }
    }

    pub fn set_style(&mut self, style: PdfStyle) {
        if style != self.style {
            self.style = style;
            self.numbers.clear();
            self.drawn = None;
        }
    }

    pub fn resize(&mut self, width: u16, height: u16, scale: f32) {
        if (width, height) == (self.width, self.height) && scale == self.scale {
            return;
        }
        let anchor = self.anchor();
        if scale != self.scale {
            self.numbers.clear();
        }
        self.width = width;
        self.height = height;
        self.scale = scale;
        self.ctx = crate::render_context(width.max(1), height.max(1));
        self.pixmap = Pixmap::new(width.max(1), height.max(1));
        self.drawn = None;
        self.restore(anchor);
        self.clamp_strip();
    }

    pub fn size(&self) -> (u16, u16, f32) {
        (self.width, self.height, self.scale)
    }

    fn s(&self) -> f64 {
        f64::from(self.scale)
    }

    fn shows_strip(&self) -> bool {
        self.strip && f64::from(self.width) / self.s() >= STRIP_MIN_WINDOW && self.count() > 0
    }

    /// Whether the thumbnail strip is asked for (it is still hidden when the
    /// window is narrow).
    pub fn strip_on(&self) -> bool {
        self.strip
    }

    pub fn set_strip(&mut self, on: bool) {
        if on != self.strip {
            let anchor = self.anchor();
            self.strip = on;
            self.restore(anchor);
        }
    }

    fn strip_width(&self) -> f64 {
        if self.shows_strip() {
            STRIP_WIDTH * self.s()
        } else {
            0.0
        }
    }

    /// The width pages are laid out in, physical pixels.
    fn column(&self) -> (f64, f64) {
        let left = self.strip_width();
        (left, (f64::from(self.width) - left).max(1.0))
    }

    fn widest(&self) -> f64 {
        self.pages
            .iter()
            .map(|(w, _)| f64::from(*w))
            .fold(1.0, f64::max)
    }

    fn tallest(&self) -> f64 {
        self.pages
            .iter()
            .map(|(_, h)| f64::from(*h))
            .fold(1.0, f64::max)
    }

    /// Physical pixels per point.
    pub fn pixels_per_point(&self) -> f64 {
        let s = self.s();
        let (_, column) = self.column();
        let margin = MARGIN * s;
        let fit_width = ((column - 2.0 * margin) / self.widest()).max(0.01);
        let fit_height = ((f64::from(self.height) - 2.0 * margin) / self.tallest()).max(0.01);
        let ppp = match self.zoom {
            Zoom::FitWidth => fit_width,
            Zoom::FitPage => fit_width.min(fit_height),
            Zoom::Percent(p) => f64::from(p) / 100.0 * s,
        };
        ppp.clamp(
            f64::from(ZOOM_MIN) / 100.0 * s,
            f64::from(ZOOM_MAX) / 100.0 * s,
        )
    }

    /// The zoom as a percentage of actual size, whatever mode it is in.
    pub fn zoom_percent(&self) -> f32 {
        (self.pixels_per_point() / self.s() * 100.0).round() as f32
    }

    pub fn zoom(&self) -> Zoom {
        self.zoom
    }

    pub fn set_zoom(&mut self, zoom: Zoom) -> bool {
        let zoom = match zoom {
            Zoom::Percent(p) => Zoom::Percent(p.clamp(ZOOM_MIN, ZOOM_MAX)),
            other => other,
        };
        if zoom == self.zoom {
            return false;
        }
        let anchor = self.anchor();
        self.zoom = zoom;
        self.restore(anchor);
        true
    }

    /// The next step up from the current zoom.
    pub fn zoom_in(&mut self) -> bool {
        let now = self.zoom_percent();
        let next = ZOOM_STEPS
            .iter()
            .copied()
            .find(|p| *p > now + 0.5)
            .unwrap_or(ZOOM_MAX);
        self.set_zoom(Zoom::Percent(next))
    }

    pub fn zoom_out(&mut self) -> bool {
        let now = self.zoom_percent();
        let next = ZOOM_STEPS
            .iter()
            .rev()
            .copied()
            .find(|p| *p < now - 0.5)
            .unwrap_or(ZOOM_MIN);
        self.set_zoom(Zoom::Percent(next))
    }

    /// Top of page `index` on the scrolled-through canvas, physical pixels.
    fn page_top(&self, index: usize) -> f64 {
        let s = self.s();
        MARGIN * s + self.tops[index] * self.pixels_per_point() + GAP * s * index as f64
    }

    fn content_height(&self) -> f64 {
        let s = self.s();
        let n = self.count();
        2.0 * MARGIN * s
            + self.tops[n] * self.pixels_per_point()
            + GAP * s * n.saturating_sub(1) as f64
    }

    fn content_width(&self) -> f64 {
        2.0 * MARGIN * self.s() + self.widest() * self.pixels_per_point()
    }

    /// Where page `index` is on screen, physical pixels.
    fn page_rect(&self, index: usize) -> Rect {
        let ppp = self.pixels_per_point();
        let (left, column) = self.column();
        let (w, h) = self.pages[index];
        let (w, h) = (f64::from(w) * ppp, f64::from(h) * ppp);
        let content = self.content_width();
        let x = if content <= column {
            left + (column - w) / 2.0
        } else {
            left + (content - w) / 2.0 - self.scroll_x
        };
        let y = self.page_top(index) - self.scroll_y;
        Rect::new(x.round(), y.round(), (x + w).round(), (y + h).round())
    }

    /// The first page whose bottom is below `y` (canvas pixels).
    fn page_at(&self, y: f64) -> usize {
        let n = self.count();
        if n == 0 {
            return 0;
        }
        let ppp = self.pixels_per_point();
        let s = self.s();
        // Binary search over page bottoms.
        let mut low = 0;
        let mut high = n - 1;
        while low < high {
            let mid = (low + high) / 2;
            let bottom = self.page_top(mid) + f64::from(self.pages[mid].1) * ppp + GAP * s / 2.0;
            if bottom <= y {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        low
    }

    /// Pages on screen, first to last.
    fn visible(&self) -> std::ops::Range<usize> {
        if self.count() == 0 {
            return 0..0;
        }
        let first = self.page_at(self.scroll_y);
        let last = self.page_at(self.scroll_y + f64::from(self.height));
        first..last + 1
    }

    /// The page the reader is on: the one covering the middle of the window,
    /// or the last page once the end is reached.
    pub fn current(&self) -> usize {
        if self.count() == 0 {
            return 0;
        }
        let (offset, max) = self.scroll_range();
        if max > 0.0 && offset >= max - 1.0 {
            return self.count() - 1;
        }
        self.page_at(self.scroll_y + f64::from(self.height) / 3.0)
    }

    /// Page and how far down it (0–1) the top of the window is, to keep the
    /// place across zooms and resizes.
    fn anchor(&self) -> Option<(usize, f64)> {
        if self.count() == 0 || self.width == 0 || self.scroll_y <= 0.0 {
            return None;
        }
        let page = self.page_at(self.scroll_y);
        let height = f64::from(self.pages[page].1) * self.pixels_per_point();
        let into = (self.scroll_y - self.page_top(page)) / height.max(1.0);
        Some((page, into))
    }

    fn restore(&mut self, anchor: Option<(usize, f64)>) {
        let Some((page, into)) = anchor else {
            self.clamp();
            return;
        };
        let height = f64::from(self.pages[page].1) * self.pixels_per_point();
        self.scroll_y = self.page_top(page) + into * height;
        self.clamp();
    }

    fn clamp(&mut self) {
        let max_y = (self.content_height() - f64::from(self.height)).max(0.0);
        self.scroll_y = self.scroll_y.clamp(0.0, max_y);
        let (_, column) = self.column();
        let max_x = (self.content_width() - column).max(0.0);
        self.scroll_x = self.scroll_x.clamp(0.0, max_x);
    }

    /// Height of a thumbnail plus its gap, for page `index`, physical pixels.
    fn thumb_size(&self, index: usize) -> (f64, f64) {
        let (w, h) = self.pages[index];
        let (w, h) = (f64::from(w), f64::from(h));
        let s = self.s();
        // Fit in a square THUMB_WIDTH a side, so landscape pages stay small.
        let fit = (THUMB_WIDTH / w).min(THUMB_WIDTH * 1.42 / h) * s;
        (w * fit, h * fit)
    }

    fn thumb_pitch(&self) -> f64 {
        (THUMB_WIDTH * 1.42 + THUMB_GAP) * self.s()
    }

    fn strip_height(&self) -> f64 {
        self.thumb_pitch() * self.count() as f64 + THUMB_GAP * self.s() / 2.0
    }

    fn clamp_strip(&mut self) {
        let max = (self.strip_height() - f64::from(self.height)).max(0.0);
        self.strip_scroll = self.strip_scroll.clamp(0.0, max);
    }

    fn thumb_rect(&self, index: usize) -> Rect {
        let s = self.s();
        let (w, h) = self.thumb_size(index);
        let cell_top = THUMB_GAP * s / 2.0 + self.thumb_pitch() * index as f64 - self.strip_scroll;
        let cell_h = THUMB_WIDTH * 1.42 * s;
        let x = (STRIP_WIDTH * s - w) / 2.0;
        let y = cell_top + (cell_h - h) / 2.0;
        Rect::new(x.round(), y.round(), (x + w).round(), (y + h).round())
    }

    /// Show page `index` at the top of the window. Returns whether the view
    /// moved.
    pub fn go_to(&mut self, index: usize) -> bool {
        if self.count() == 0 {
            return false;
        }
        let index = index.min(self.count() - 1);
        let before = self.scroll_y;
        self.scroll_y = self.page_top(index) - MARGIN * self.s() / 2.0;
        self.clamp();
        self.reveal_thumb(index);
        self.scroll_y != before
    }

    /// Show a point of page `index` (in points from its top-left corner)
    /// near the top of the window.
    pub fn go_to_point(&mut self, index: usize, y: f32) -> bool {
        if index >= self.count() {
            return false;
        }
        let before = self.scroll_y;
        let ppp = self.pixels_per_point();
        self.scroll_y = self.page_top(index) + f64::from(y) * ppp - MARGIN * self.s();
        self.clamp();
        self.reveal_thumb(index);
        self.scroll_y != before
    }

    fn reveal_thumb(&mut self, index: usize) {
        let pitch = self.thumb_pitch();
        let top = pitch * index as f64;
        let bottom = top + pitch;
        if top < self.strip_scroll {
            self.strip_scroll = top;
        } else if bottom > self.strip_scroll + f64::from(self.height) {
            self.strip_scroll = bottom - f64::from(self.height) + THUMB_GAP * self.s();
        }
        self.clamp_strip();
    }

    pub fn next_page(&mut self) -> bool {
        self.go_to(self.current() + 1)
    }

    pub fn previous_page(&mut self) -> bool {
        let current = self.current();
        // On a page whose top is above the window, go to its top first.
        if self.page_top(current) < self.scroll_y - 1.0 {
            return self.go_to(current);
        }
        current > 0 && self.go_to(current - 1)
    }

    pub fn first_page(&mut self) -> bool {
        self.go_to(0)
    }

    pub fn last_page(&mut self) -> bool {
        self.go_to(self.count().saturating_sub(1))
    }

    /// Scroll by a window's height, less a little to keep context.
    pub fn page_down(&mut self, down: bool) -> bool {
        let step = (f64::from(self.height) - 2.0 * LINE_STEP * self.s()).max(LINE_STEP * self.s());
        self.scroll_by(if down { step } else { -step })
    }

    /// A click (physical pixels): on a thumbnail, goes to that page.
    pub fn press(&mut self, x: f64, y: f64) -> bool {
        if x >= self.strip_width() || self.count() == 0 {
            return false;
        }
        let index =
            ((y + self.strip_scroll - THUMB_GAP * self.s() / 4.0) / self.thumb_pitch()).floor();
        if index < 0.0 {
            return false;
        }
        self.go_to((index as usize).min(self.count() - 1)) || true
    }

    /// Scroll the pages by physical pixels.
    pub fn scroll_by(&mut self, delta: f64) -> bool {
        let before = self.scroll_y;
        self.scroll_y += delta;
        self.clamp();
        self.scroll_y != before
    }

    /// The wheel or trackpad at `x` (physical pixels): over the strip it
    /// scrolls the strip, elsewhere the pages, both ways.
    pub fn wheel(&mut self, x: f64, dx: f64, dy: f64) -> bool {
        if x < self.strip_width() {
            let before = self.strip_scroll;
            self.strip_scroll += dy;
            self.clamp_strip();
            return self.strip_scroll != before;
        }
        let before = (self.scroll_x, self.scroll_y);
        self.scroll_x += dx;
        self.scroll_y += dy;
        self.clamp();
        (self.scroll_x, self.scroll_y) != before
    }

    /// Scroll offset and its bound, physical pixels.
    pub fn scroll_range(&self) -> (f64, f64) {
        (
            self.scroll_y,
            (self.content_height() - f64::from(self.height)).max(0.0),
        )
    }

    pub fn set_scroll(&mut self, offset: f64) -> bool {
        let before = self.scroll_y;
        self.scroll_y = offset;
        self.clamp();
        self.scroll_y != before
    }

    /// Thumbnail scale for page `index`: pixels per point.
    fn thumb_scale(&self, index: usize) -> f32 {
        let (w, _) = self.thumb_size(index);
        (w / f64::from(self.pages[index].0)) as f32
    }

    /// Pages to render, most needed first, as (page, pixels per point): those
    /// on screen at the current zoom, one more each side, then the visible
    /// thumbnails. Pages already rendered at that scale are left out.
    pub fn wanted(&self) -> Vec<(usize, f32)> {
        let mut wanted = Vec::new();
        if self.count() == 0 || self.width == 0 {
            return wanted;
        }
        let ppp = self.pixels_per_point() as f32;
        let visible = self.visible();
        let around = visible.start.saturating_sub(1)..(visible.end + 1).min(self.count());
        let current = self.current();
        let mut pages: Vec<usize> = around.collect();
        pages.sort_by_key(|p| p.abs_diff(current));
        let pressure = self.pressure();
        for page in pages {
            if self.failed.contains(&page)
                || self
                    .declined
                    .get(&page)
                    .is_some_and(|d| d.still_holds(&pressure))
            {
                continue;
            }
            // A thumbnail made at this scale does as well.
            let fresh = [&self.shots, &self.thumbs].iter().any(|held| {
                held.get(&page)
                    .is_some_and(|shot| (shot.scale / ppp - 1.0).abs() <= SCALE_TOLERANCE)
            });
            if !fresh {
                wanted.push((page, ppp * self.factors[page]));
            }
        }
        if self.shows_strip() {
            for page in self.visible_thumbs() {
                if self.failed.contains(&page) || self.thumbs.contains_key(&page) {
                    continue;
                }
                // A main rendering at the thumbnail's scale does as well.
                let scale = self.thumb_scale(page);
                let made = self
                    .shots
                    .get(&page)
                    .is_some_and(|shot| (shot.scale / scale - 1.0).abs() <= SCALE_TOLERANCE);
                if !made {
                    wanted.push((page, scale * self.factors[page]));
                }
            }
        }
        wanted
    }

    fn visible_thumbs(&self) -> std::ops::Range<usize> {
        let pitch = self.thumb_pitch();
        let first = (self.strip_scroll / pitch).floor().max(0.0) as usize;
        let last = ((self.strip_scroll + f64::from(self.height)) / pitch).ceil() as usize;
        first.min(self.count())..(last + 1).min(self.count())
    }

    /// A rendered page arrives: premultiplied RGBA, `width * height * 4`
    /// bytes, rendered at `scale` pixels per point. Returns whether it shows.
    pub fn insert(
        &mut self,
        page: usize,
        scale: f32,
        width: u32,
        height: u32,
        pixels: Vec<u8>,
    ) -> bool {
        if page >= self.count() {
            return false;
        }
        // Back to the scale of the laid-out size.
        let scale = scale / self.factors[page];
        let (Ok(w), Ok(h)) = (u16::try_from(width), u16::try_from(height)) else {
            return false;
        };
        if pixels.len() != usize::from(w) * usize::from(h) * 4 || w == 0 || h == 0 {
            return false;
        }
        if pixels.len() > self.budget {
            // Too big to keep at all: shown blank rather than asked for
            // again and again.
            self.mark_failed(page);
            return false;
        }
        // Same bytes, no copy; the copy is for a buffer whose capacity is
        // not a multiple of four.
        let pixels: Vec<PremulRgba8> = match bytemuck::allocation::try_cast_vec(pixels) {
            Ok(pixels) => pixels,
            Err((_, pixels)) => pixels
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| PremulRgba8 {
                    r: p[0],
                    g: p[1],
                    b: p[2],
                    a: p[3],
                })
                .collect(),
        };
        self.clock += 1;
        let shot = Shot {
            scale,
            pixmap: Arc::new(Pixmap::from_parts_with_opacity(pixels, w, h, false)),
            used: self.clock,
        };
        let is_thumb =
            self.shows_strip() && (scale / self.thumb_scale(page) - 1.0).abs() <= SCALE_TOLERANCE;
        let main = (scale / self.pixels_per_point() as f32 - 1.0).abs() <= SCALE_TOLERANCE;
        if is_thumb {
            // At the same scale as a main page it serves as both (one
            // picture, counted once).
            self.thumbs.insert(page, shot.clone());
        }
        if main || !is_thumb {
            // A page at another scale than now (the zoom changed since it
            // was asked for) is still better than a blank page.
            let better = self.shots.get(&page).is_none_or(|old| {
                let want = self.pixels_per_point() as f32;
                (scale - want).abs() <= (old.scale - want).abs()
            });
            if better {
                self.shots.insert(page, shot);
            }
        }
        self.forget_far();
        self.enforce_budget();
        if !self.shots.contains_key(&page) && !self.thumbs.contains_key(&page) {
            // No room beside what is on screen.
            let pressure = self.pressure();
            self.declined.insert(page, pressure);
        }
        self.version += 1;
        true
    }

    /// A page that cannot be drawn: shown blank, not asked for again.
    pub fn mark_failed(&mut self, page: usize) {
        if page < self.count() && self.failed.insert(page) {
            self.version += 1;
        }
    }

    /// Drop renderings far from what is on screen.
    fn forget_far(&mut self) {
        let visible = self.visible();
        let keep = visible.start.saturating_sub(KEEP_AROUND)..visible.end + KEEP_AROUND;
        self.shots.retain(|page, _| keep.contains(page));
        let thumbs = self.visible_thumbs();
        let keep = thumbs.start.saturating_sub(THUMBS_AROUND)..thumbs.end + THUMBS_AROUND;
        self.thumbs.retain(|page, _| keep.contains(page));
    }

    pub fn needs_render(&self) -> bool {
        self.drawn.as_ref() != Some(&self.state())
    }

    fn state(&self) -> Drawn {
        Drawn {
            scroll: (self.scroll_x, self.scroll_y),
            strip_scroll: self.strip_scroll,
            size: (self.width, self.height),
            scale: self.scale,
            zoom: self.zoom,
            strip: self.strip,
            current: self.current(),
            version: self.version,
        }
    }

    pub fn render(&mut self) -> &Pixmap {
        if !self.needs_render() {
            return &self.pixmap;
        }
        if self.released {
            self.released = false;
            self.ctx = crate::render_context(self.width.max(1), self.height.max(1));
            self.pixmap = Pixmap::new(self.width.max(1), self.height.max(1));
        }
        self.drawn = Some(self.state());
        let (w, h) = (f64::from(self.width), f64::from(self.height));
        let s = self.s();
        let style = self.style.clone();
        self.ctx.reset();
        self.ctx.set_fill_rule(FillRule::NonZero);
        self.ctx.set_transform(Affine::IDENTITY);
        self.ctx.set_paint(color(style.background));
        self.ctx.fill_rect(&Rect::new(0.0, 0.0, w, h));

        let hairline = s.round().max(1.0);
        let visible = self.visible();
        self.masks.retain(|(page, _), _| visible.contains(page));
        for index in visible {
            let rect = self.page_rect(index);
            // A thin edge, so white pages stand out from a light background.
            self.ctx.set_paint(color(style.hairline));
            self.ctx.fill_rect(&rect.inflate(hairline, hairline));
            self.ctx.set_paint(Color::WHITE);
            self.ctx.fill_rect(&rect);
            self.clock += 1;
            let clock = self.clock;
            if let Some(shot) = self.shots.get_mut(&index) {
                shot.used = clock;
                let pixmap = shot.pixmap.clone();
                draw_image(&mut self.ctx, &pixmap, rect, None, Affine::IDENTITY);
            } else if let Some(thumb) = self.thumbs.get_mut(&index) {
                thumb.used = clock;
                let pixmap = thumb.pixmap.clone();
                draw_image(&mut self.ctx, &pixmap, rect, None, Affine::IDENTITY);
            }
            self.draw_marks(index, rect, &style);
        }

        if self.shows_strip() {
            let strip = self.strip_width();
            self.ctx.set_paint(color(style.strip));
            self.ctx.fill_rect(&Rect::new(0.0, 0.0, strip, h));
            self.ctx.set_paint(color(style.hairline));
            self.ctx
                .fill_rect(&Rect::new(strip - hairline, 0.0, strip, h));
            self.ctx
                .push_clip_layer(&Rect::new(0.0, 0.0, strip, h).to_path(0.1));
            let current = self.current();
            for index in self.visible_thumbs() {
                let rect = self.thumb_rect(index);
                self.ctx.set_paint(Color::WHITE);
                self.ctx.fill_rect(&rect);
                self.clock += 1;
                let clock = self.clock;
                let shot = match self.thumbs.get_mut(&index) {
                    Some(shot) => Some(shot),
                    None => self.shots.get_mut(&index),
                };
                if let Some(shot) = shot {
                    shot.used = clock;
                    let pixmap = shot.pixmap.clone();
                    draw_image(&mut self.ctx, &pixmap, rect, None, Affine::IDENTITY);
                }
                let selected = index == current;
                if selected {
                    let border = (2.0 * s).round();
                    self.ctx.set_paint(color(style.accent));
                    self.ctx.set_stroke(Stroke::new(border));
                    self.ctx.stroke_rect(&rect.inflate(border, border));
                } else {
                    self.ctx.set_paint(color(style.hairline));
                    self.ctx.set_stroke(Stroke::new(hairline));
                    self.ctx
                        .stroke_rect(&rect.inflate(hairline / 2.0, hairline / 2.0));
                }
                let number = self.number(index, selected);
                let x = (STRIP_WIDTH * s - f64::from(number.width())) / 2.0;
                self.paint(&number, x, rect.y1 + 4.0 * s);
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
        if self.numbers.len() > 512 {
            self.numbers.clear();
        }
        let color = if selected {
            self.style.accent
        } else {
            self.style.secondary
        };
        let paragraph = Arc::new(simple(
            &mut self.shaper,
            &(index + 1).to_string(),
            11.0,
            color,
            self.scale,
            Align::Center,
        ));
        self.numbers.insert((index, selected), paragraph.clone());
        paragraph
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
}

#[cfg(test)]
mod tests {
    use super::*;

    fn letter(count: usize) -> PdfView {
        let mut view = PdfView::new(vec![(612.0, 792.0); count]);
        view.resize(1000, 800, 1.0);
        view
    }

    fn solid(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
        rgba.repeat((width * height) as usize)
    }

    #[test]
    fn fit_width_fills_the_column() {
        let view = letter(3);
        let column = 1000.0 - STRIP_WIDTH;
        let ppp = view.pixels_per_point();
        assert!((612.0 * ppp - (column - 2.0 * MARGIN)).abs() < 0.01);
        let rect = view.page_rect(0);
        assert_eq!(rect.y0, MARGIN);
        assert!((rect.x0 - (STRIP_WIDTH + MARGIN)).abs() <= 1.0);
    }

    #[test]
    fn only_pages_near_the_window_are_wanted() {
        let mut view = letter(100);
        let wanted = view.wanted();
        let pages: Vec<usize> = wanted.iter().map(|(p, _)| *p).collect();
        // Page 0 is on screen and page 1 is the one after; then thumbnails.
        assert_eq!(&pages[..2], &[0, 1]);
        assert!(wanted.len() < 20, "{wanted:?}");
        view.go_to(50);
        assert_eq!(view.current(), 50);
        let main: Vec<usize> = view
            .wanted()
            .iter()
            .filter(|(_, s)| (*s as f64 - view.pixels_per_point()).abs() < 1e-3)
            .map(|(p, _)| *p)
            .collect();
        assert_eq!(main[0], 50);
        assert!(main.iter().all(|p| (48..=52).contains(p)), "{main:?}");
    }

    #[test]
    fn rendered_pages_are_not_wanted_again_until_the_zoom_changes() {
        let mut view = letter(2);
        let ppp = view.pixels_per_point() as f32;
        let (w, h) = ((612.0 * ppp) as u32, (792.0 * ppp) as u32);
        assert!(view.insert(0, ppp, w, h, solid(w, h, [255, 0, 0, 255])));
        assert!(!view.wanted().iter().any(|(p, s)| *p == 0 && *s == ppp));
        view.set_zoom(Zoom::Percent(200.0));
        assert!(view.wanted().contains(&(0, 2.0)));
        // The old rendering is drawn stretched meanwhile.
        let pixmap = view.render();
        let rect_center = |p: &Pixmap, x: u16, y: u16| p.sample(x, y);
        let c = rect_center(pixmap, 600, 400);
        assert_eq!((c.r, c.g, c.b), (255, 0, 0));
    }

    #[test]
    fn zoom_steps_and_limits() {
        let mut view = letter(1);
        view.set_zoom(Zoom::Percent(100.0));
        assert_eq!(view.zoom_percent(), 100.0);
        view.zoom_in();
        assert_eq!(view.zoom_percent(), 125.0);
        view.zoom_out();
        view.zoom_out();
        assert_eq!(view.zoom_percent(), 90.0);
        view.set_zoom(Zoom::Percent(5000.0));
        assert_eq!(view.zoom_percent(), ZOOM_MAX);
        for _ in 0..30 {
            view.zoom_out();
        }
        assert_eq!(view.zoom_percent(), ZOOM_MIN);
        view.set_zoom(Zoom::FitPage);
        let ppp = view.pixels_per_point();
        assert!(792.0 * ppp <= 800.0 - 2.0 * MARGIN + 0.01);
    }

    #[test]
    fn zooming_keeps_the_place() {
        let mut view = letter(40);
        view.go_to(20);
        view.scroll_by(100.0);
        let before = view.current();
        view.zoom_in();
        view.zoom_in();
        assert_eq!(view.current(), before);
        view.set_zoom(Zoom::Percent(50.0));
        assert!(view.current().abs_diff(before) <= 1);
    }

    #[test]
    fn clicking_a_thumbnail_goes_to_its_page() {
        let mut view = letter(30);
        let target = view.thumb_rect(3);
        assert!(view.press(target.center().x, target.center().y));
        assert_eq!(view.current(), 3);
        // Clicks right of the strip do nothing.
        assert!(!view.press(STRIP_WIDTH + 10.0, 10.0));
    }

    #[test]
    fn the_strip_is_hidden_in_narrow_windows_and_on_request() {
        let mut view = letter(3);
        assert!(view.shows_strip());
        view.resize(400, 800, 1.0);
        assert!(!view.shows_strip());
        view.resize(1000, 800, 1.0);
        view.set_strip(false);
        assert!(!view.shows_strip());
        assert!(
            view.wanted()
                .iter()
                .all(|(_, s)| (*s as f64 - view.pixels_per_point()).abs() < 1e-3)
        );
    }

    #[test]
    fn wide_pages_scroll_sideways_when_zoomed() {
        let mut view = letter(1);
        view.set_zoom(Zoom::Percent(400.0));
        let before = view.page_rect(0).x0;
        assert!(view.wheel(500.0, 300.0, 0.0));
        assert_eq!(view.page_rect(0).x0, before - 300.0);
        // At fit width there is nothing to scroll sideways.
        view.set_zoom(Zoom::FitWidth);
        assert!(!view.wheel(500.0, 300.0, 0.0));
    }

    #[test]
    fn far_pages_are_forgotten() {
        let mut view = letter(50);
        let ppp = view.pixels_per_point() as f32;
        let (w, h) = ((612.0 * ppp) as u32, (792.0 * ppp) as u32);
        view.insert(0, ppp, w, h, solid(w, h, [0, 0, 0, 255]));
        view.go_to(40);
        view.insert(40, ppp, w, h, solid(w, h, [0, 0, 0, 255]));
        assert!(!view.shots.contains_key(&0));
        assert!(view.shots.contains_key(&40));
        // Wrong sizes are refused.
        assert!(!view.insert(1, ppp, 10, 10, vec![0; 12]));
    }

    #[test]
    fn what_is_on_screen_is_not_dropped_for_the_budget() {
        let mut view = PdfView::new(vec![(100.0, 100.0); 6]);
        // Without the strip; pages 0 and 1 are on screen, page 2 is the one
        // after.
        view.set_strip(false);
        view.resize(1000, 1800, 1.0);
        let on = view.visible();
        let next = on.end;
        assert!(on.len() >= 2 && next < 6, "{on:?}");
        let ppp = view.pixels_per_point() as f32;
        let one = 10 * 10 * 4;
        view.set_pixel_budget(one);
        for page in on.clone().rev() {
            view.insert(page, ppp, 10, 10, vec![0; one]);
        }
        // Over the budget with the visible pages alone: all stay.
        assert_eq!(view.pixel_bytes(), on.len() * one);
        // A page beside them finds no room, and is not asked for again.
        view.insert(next, ppp, 10, 10, vec![0; one]);
        assert!(!view.shots.contains_key(&next));
        assert!(view.wanted().iter().all(|(p, _)| *p != next));
        assert_eq!(view.pixel_bytes(), on.len() * one);
    }

    #[test]
    fn the_last_page_is_current_at_the_end() {
        let mut view = PdfView::new(vec![(612.0, 792.0), (612.0, 200.0)]);
        view.resize(1000, 800, 1.0);
        view.set_scroll(f64::MAX);
        assert_eq!(view.current(), 1);
        assert!(view.previous_page());
        assert_eq!(view.current(), 0);
    }
}
