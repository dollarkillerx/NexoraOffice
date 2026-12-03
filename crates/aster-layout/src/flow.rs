//! Pagination: sections, columns, pages and what goes where.
//!
//! Blocks are placed one after the other into the current column of the
//! current page. A paragraph is placed in fragments of whole lines; a table
//! row by row; when the column is full the cursor moves to the next column,
//! and after the last to a new page.
//!
//! The pages of a vertical section (`Section::direction`) are laid out as
//! horizontal pages with width and height exchanged (`virtual_geom`), and
//! turned onto the real page in `finish` with the machinery of `turned.rs`:
//! the headers and footers are put on the real page afterwards, floating
//! pictures are placed on the real page (`Cx::float_rect`) and text does not
//! wrap around them, and the lines of tables are not recorded.

use std::collections::hash_map::Entry as MapEntry;
use std::sync::Arc;

use aster_writer::numbering::format_number;
use aster_writer::{
    Block, Break, Document, Inline, MarginalSlot, Marginals, NumberFormat, Paragraph, Path, Pos,
    Section, SectionStart, StoryId, Table, Wrap, WrapText,
};

use crate::cx::{
    Cx, EmitCtx, Entry, Frag, Layers, Layouter, Out, ParaBox, ParaEntry, Paths, RealPage, Stack,
    gap, pads, space_before,
};
use crate::display::{Item, Page, Rect, RuleStyle, Turn};
use crate::outline::Clearance;
use crate::query::{Layout, OutlineEntry, PageInfo, TableGrid};
use crate::shape::{NoteNumbers, Obstacle, PageValues, emu_pt, outline_text, pt};
use crate::table::{Slice, TableLayout};

const EPS: f32 = 0.01;
/// Room between the body and the footnote separator, points.
const NOTE_GAP: f32 = 6.0;
/// Most pages a document is laid out into; the rest is dropped.
const MAX_PAGES: usize = 20_000;

#[derive(Clone)]
struct Region {
    top: f32,
    cols: Vec<(f32, f32)>,
    separator: bool,
    used_bottom: f32,
    /// How far down each column is filled: what balancing the columns is
    /// worked out from.
    fills: Vec<f32>,
}

impl Region {
    fn new(top: f32, cols: Vec<(f32, f32)>, separator: bool) -> Self {
        let fills = vec![top; cols.len()];
        Self {
            top,
            cols,
            separator,
            used_bottom: top,
            fills,
        }
    }

    /// Note that column `col` is filled down to `y`.
    fn fill(&mut self, col: usize, y: f32) {
        self.used_bottom = self.used_bottom.max(y);
        if let Some(f) = self.fills.get_mut(col) {
            *f = f.max(y);
        }
    }
}

#[derive(Clone)]
struct PageState {
    width: f32,
    height: f32,
    number: u32,
    section: usize,
    sec: Arc<Section>,
    layers: Layers,
    regions: Vec<Region>,
    margin: Rect,
    body_top: f32,
    body_bottom: f32,
    header_height: f32,
    footer_height: f32,
    header: Option<usize>,
    footer: Option<usize>,
    notes: Vec<NoteSlice>,
    note_height: f32,
    /// Floating drawings that text stops above and continues below.
    obstructions: Vec<Rect>,
    /// Floating drawings that text flows beside (with their clearance).
    wraps: Vec<Obstacle>,
    used: bool,
    page_in_section: usize,
    /// A page of a vertical section: what the page was laid out as is
    /// turned onto this real page when the layout is finished.
    real: Option<RealPage>,
}

/// A footnote, or the part of one that is on a page: the lines of `stack`
/// whose tops are in `from..to`. A note too long for the room it was given
/// continues on the next pages.
#[derive(Clone)]
struct NoteSlice {
    id: i32,
    stack: Arc<Stack>,
    from: f32,
    to: f32,
}

impl NoteSlice {
    fn whole(id: i32, stack: Arc<Stack>) -> Self {
        let to = stack.height;
        Self {
            id,
            stack,
            from: 0.0,
            to,
        }
    }

    fn height(&self) -> f32 {
        self.to - self.from
    }

    fn is_whole(&self) -> bool {
        self.from <= 0.0 && self.to >= self.stack.height - EPS
    }
}

/// Where a note's stack may be cut after `from` so that what is before the
/// cut is at most `room` high: the top of the furthest line or table that
/// does. The end of the stack if all of it fits; `from` if not even the first
/// line does.
fn cut_note(stack: &Stack, from: f32, room: f32) -> f32 {
    if stack.height - from <= room + EPS {
        return stack.height;
    }
    let mut best = from;
    for entry in &stack.entries {
        let tops: Vec<f32> = match entry {
            Entry::Para(p) => p.shaped.lines().iter().map(|l| p.top + l.top).collect(),
            Entry::Table(_, _, top) => vec![*top],
        };
        for top in tops {
            if top > best + EPS && top - from <= room + EPS {
                best = top;
            }
        }
    }
    best
}

/// The top of the first line or table of a stack after `from`.
fn next_cut(stack: &Stack, from: f32) -> f32 {
    let mut best = stack.height;
    for entry in &stack.entries {
        let tops: Vec<f32> = match entry {
            Entry::Para(p) => p.shaped.lines().iter().map(|l| p.top + l.top).collect(),
            Entry::Table(_, _, top) => vec![*top],
        };
        for top in tops {
            if top > from + EPS && top < best {
                best = top;
            }
        }
    }
    best
}

/// A line placed on the page along with the notes it refers to: what of them
/// goes on this page, and what goes on after.
struct Pend {
    line: usize,
    slice: NoteSlice,
    carry: Vec<NoteSlice>,
}

impl PageState {
    /// Text keeps away from a floating drawing's `rect`: beside it, or above
    /// and below it only.
    /// `side` says which sides of it text goes on; `column` is the column
    /// it is in, which a side taken away is taken to the end of.
    fn keep_clear(&mut self, clear: &Clearance, column: (f32, f32)) {
        // Text does not wrap around floating drawings in a vertical section.
        if self.real.is_some() {
            return;
        }
        match clear.wrap {
            Wrap::Square | Wrap::Tight => {
                let (x0, x1) = (column.0, column.0 + column.1);
                let side = clear.side;
                let widen = |rect: Rect| match side {
                    WrapText::Left => Rect::new(rect.x0, rect.y0, rect.x1.max(x1), rect.y1),
                    WrapText::Right => Rect::new(rect.x0.min(x0), rect.y0, rect.x1, rect.y1),
                    _ => rect,
                };
                let slabs = clear.outline.map(|o| o.slabs()).unwrap_or_default();
                // Along the outline: one obstacle per slab of it; without
                // one (or one that covers nothing) the whole rectangle.
                let rects = if slabs.is_empty() {
                    vec![clear.rect]
                } else {
                    slabs
                };
                for rect in rects {
                    let obstacle = Obstacle {
                        rect: widen(rect),
                        largest: side == WrapText::Largest,
                    };
                    if !self.wraps.contains(&obstacle) {
                        self.wraps.push(obstacle);
                    }
                }
            }
            Wrap::TopAndBottom => {
                if !self.obstructions.contains(&clear.rect) {
                    self.obstructions.push(clear.rect);
                }
            }
            Wrap::None => {}
        }
    }
}

/// The shape of a section's pages.
#[derive(Clone)]
struct Geom {
    width: f32,
    height: f32,
    margin: Rect,
    cols: Vec<(f32, f32)>,
    separator: bool,
    /// What paragraphs are shaped for: the narrowest column.
    shape_width: f32,
}

/// The geometry of an odd page (or of every page when the margins are not
/// mirrored). The gutter is on the left, or on the top when `gutter_at_top`.
fn geometry(sec: &Section, gutter_at_top: bool) -> Geom {
    let width = pt(sec.page.0).max(1.0);
    let height = pt(sec.page.1).max(1.0);
    let m = &sec.margins;
    let (side_gutter, top_gutter) = if gutter_at_top {
        (0, m.gutter)
    } else {
        (m.gutter, 0)
    };
    let left = pt(m.left + side_gutter).max(0.0).min(width - 1.0);
    let right = (width - pt(m.right).max(0.0)).max(left + 1.0);
    let top = pt(m.top + top_gutter).max(0.0).min(height - 1.0);
    let bottom = (height - pt(m.bottom).max(0.0)).max(top + 1.0);
    let margin = Rect::new(left, top, right, bottom);
    let text = right - left;
    let n = (sec.columns.count.max(1) as usize).min(64);
    let mut cols = Vec::new();
    if sec.columns.widths.is_empty() || n == 1 {
        let space = pt(sec.columns.space).max(0.0);
        let each = ((text - space * (n - 1) as f32) / n as f32).max(1.0);
        for i in 0..n {
            cols.push((left + i as f32 * (each + space), each));
        }
    } else {
        let mut x = left;
        for (w, space) in sec.columns.widths.iter().take(n) {
            let w = pt(*w).max(1.0);
            cols.push((x, w));
            x += w + pt(*space).max(0.0);
        }
    }
    let shape_width = cols
        .iter()
        .map(|c| c.1)
        .fold(f32::INFINITY, f32::min)
        .max(1.0);
    Geom {
        width,
        height,
        margin,
        cols,
        separator: sec.columns.separator && n > 1,
        shape_width,
    }
}

impl Geom {
    /// The geometry of an even page when the margins are mirrored: the text
    /// area has the same size, moved so that the left margin is the right
    /// one and the gutter is on the right (on the inside of the page that
    /// faces the odd one). A gutter at the top is not mirrored.
    fn mirrored(&self, sec: &Section, gutter_at_top: bool) -> Geom {
        let m = &sec.margins;
        let side_gutter = if gutter_at_top { 0 } else { m.gutter };
        let wanted = pt(m.right).max(0.0) - pt(m.left + side_gutter).max(0.0);
        let dx = wanted.clamp(-self.margin.x0, self.width - self.margin.x1);
        let mut out = self.clone();
        out.margin = Rect::new(
            self.margin.x0 + dx,
            self.margin.y0,
            self.margin.x1 + dx,
            self.margin.y1,
        );
        for col in &mut out.cols {
            col.0 += dx;
        }
        out
    }
}

/// The geometry a vertical section's pages are laid out with: the page
/// turned a quarter turn, so that the lines run along its width and stack
/// down its height. `real` is the geometry of the page as it is printed;
/// the columns of the section divide the line length (they stack from the
/// top of the real page down).
fn virtual_geom(sec: &Section, real: &Geom, turn: Turn) -> Geom {
    let (w, h) = (real.width, real.height);
    let m = real.margin;
    let (left, top, right, bottom) = match turn {
        // The first line is at the right edge of the real page.
        Turn::Cw => (m.y0, w - m.x1, m.y1, w - m.x0),
        _ => (h - m.y1, m.x0, h - m.y0, m.x1),
    };
    let text = right - left;
    let n = (sec.columns.count.max(1) as usize).min(64);
    let mut cols = Vec::new();
    if sec.columns.widths.is_empty() || n == 1 {
        let space = pt(sec.columns.space).max(0.0);
        let each = ((text - space * (n - 1) as f32) / n as f32).max(1.0);
        for i in 0..n {
            cols.push((left + i as f32 * (each + space), each));
        }
    } else {
        let mut x = left;
        for (cw, space) in sec.columns.widths.iter().take(n) {
            let cw = pt(*cw).max(1.0);
            cols.push((x, cw));
            x += cw + pt(*space).max(0.0);
        }
    }
    let shape_width = cols
        .iter()
        .map(|c| c.1)
        .fold(f32::INFINITY, f32::min)
        .max(1.0);
    Geom {
        width: h,
        height: w,
        margin: Rect::new(left, top, right, bottom),
        cols,
        separator: sec.columns.separator && n > 1,
        shape_width,
    }
}

/// A vertical section being laid out.
#[derive(Clone)]
struct VSec {
    turn: Turn,
    upright: bool,
    /// Where the laid-out page's origin is on the real page.
    origin: (f32, f32),
    real: Geom,
}

struct Flow<'a, 'b> {
    cx: &'b mut Cx<'a>,
    doc: &'a Document,
    pages: Vec<PageState>,
    frags: Vec<Frag>,
    grids: Vec<TableGrid>,
    outline: Vec<OutlineEntry>,
    section: usize,
    sec: Arc<Section>,
    geom: Geom,
    /// The section being placed is vertical.
    vsec: Option<VSec>,
    col: usize,
    y: f32,
    col_empty: bool,
    overflowed: bool,
    next_number: u32,
    pending_start: Option<u32>,
    prev: Option<Arc<Paragraph>>,
    sections_pages: Vec<usize>,
    /// Notes that did not fit where their reference is: the rest of them goes
    /// at the bottom of the next page.
    carry: Vec<NoteSlice>,
    /// The height of a line of the text being placed, what a page of notes
    /// leaves room for at least.
    line_hint: f32,
    /// Where a keep-with-next chain stops: the end of the section when the
    /// next one starts on a page of its own (nothing of it is on this page
    /// to keep with), else the end of the document.
    chain_end: usize,
    /// While the columns of a section are being balanced: how far down the
    /// page they may go.
    cap: Option<Cap>,
}

/// The depth the columns of a section may be filled to on one page, when
/// they are balanced.
#[derive(Clone, Copy)]
struct Cap {
    page: usize,
    height: f32,
}

/// What `Flow` has to be put back to, to place a section again.
struct Snapshot {
    pages: usize,
    last: Option<PageState>,
    frags: usize,
    grids: usize,
    outline: usize,
    redirects: usize,
    section: usize,
    sec: Arc<Section>,
    geom: Geom,
    col: usize,
    y: f32,
    col_empty: bool,
    overflowed: bool,
    next_number: u32,
    pending_start: Option<u32>,
    prev: Option<Arc<Paragraph>>,
    sections_pages: Vec<usize>,
    carry: Vec<NoteSlice>,
    line_hint: f32,
}

fn collect_notes(doc: &Document) -> NoteNumbers {
    let mut numbers = NoteNumbers::default();
    // Where the scan is: references are numbered in the format of the
    // section they are in.
    struct Scan<'a> {
        doc: &'a Document,
        sections: Vec<(usize, &'a Arc<Section>)>,
        section: usize,
    }
    impl Scan<'_> {
        fn formats(&self) -> (NumberFormat, NumberFormat) {
            let settings = &self.doc.settings;
            let sec = self.sections.get(self.section).map(|(_, s)| *s);
            (
                sec.and_then(|s| s.footnote_format.clone())
                    .unwrap_or_else(|| settings.footnote_format.clone()),
                sec.and_then(|s| s.endnote_format.clone())
                    .unwrap_or_else(|| settings.endnote_format.clone()),
            )
        }
    }
    fn scan(blocks: &[Block], numbers: &mut NoteNumbers, at: &mut Scan<'_>, top: bool) {
        for block in blocks {
            match block {
                Block::Paragraph(p) => {
                    for run in &p.runs {
                        match run.kind {
                            Inline::Footnote(id) => {
                                let next = numbers.foot.len() as u32 + 1;
                                if let MapEntry::Vacant(e) = numbers.foot.entry(id) {
                                    e.insert(next);
                                    numbers.foot_format.insert(id, at.formats().0);
                                }
                            }
                            Inline::Endnote(id) => {
                                let next = numbers.end.len() as u32 + 1;
                                if let MapEntry::Vacant(e) = numbers.end.entry(id) {
                                    e.insert(next);
                                    numbers.end_format.insert(id, at.formats().1);
                                }
                            }
                            _ => {}
                        }
                    }
                    if top && p.section.is_some() {
                        at.section += 1;
                    }
                }
                Block::Table(t) => {
                    for row in &t.rows {
                        for cell in &row.cells {
                            scan(&cell.blocks, numbers, at, false);
                        }
                    }
                }
            }
        }
    }
    let mut at = Scan {
        doc,
        sections: doc.sections(),
        section: 0,
    };
    scan(&doc.body.blocks, &mut numbers, &mut at, true);
    numbers
}

impl Layouter {
    /// Lay a document out into pages.
    pub fn layout(&mut self, document: &Document) -> Layout {
        self.begin();
        let notes = collect_notes(document);
        let markup = self.markup().then(|| crate::shape::Markup::new(document));
        let authors = markup
            .as_ref()
            .map(|m| m.authors.clone())
            .unwrap_or_default();
        let shown = markup.is_some();
        let sections = document.sections();
        let first: Arc<Section> = sections
            .first()
            .map(|(_, s)| (*s).clone())
            .unwrap_or_default();
        let geom = geometry(&first, document.settings.gutter_at_top);
        let first_section = first.clone();
        let section_breaks = if self.marks() {
            sections
                .windows(2)
                .map(|pair| (Arc::as_ptr(pair[0].1) as usize, pair[1].1.start))
                .collect()
        } else {
            Vec::new()
        };
        let mut cx = Cx {
            lay: self,
            doc: document,
            notes,
            grid: None,
            max_object: 1.0,
            background: None,
            text_color: None,
            redirects: Vec::new(),
            page_values: None,
            markup,
            boxes: None,
            section_breaks,
            turned: false,
            vsection: false,
            turn_depth: 0.0,
            turn_marks: Vec::new(),
        };
        let mut flow = Flow {
            cx: &mut cx,
            doc: document,
            pages: Vec::new(),
            frags: Vec::new(),
            grids: Vec::new(),
            outline: Vec::new(),
            section: 0,
            sec: first_section,
            geom,
            vsec: None,
            col: 0,
            y: 0.0,
            col_empty: true,
            overflowed: false,
            next_number: 1,
            pending_start: None,
            prev: None,
            sections_pages: Vec::new(),
            carry: Vec::new(),
            line_hint: 12.0,
            chain_end: usize::MAX,
            cap: None,
        };
        flow.run();
        let mut layout = flow.finish();
        layout.markup = shown;
        layout.authors = authors;
        layout.fitted = std::mem::take(&mut self.fitted);
        self.finish();
        layout
    }
}

impl Flow<'_, '_> {
    fn run(&mut self) {
        let sections = self.doc.sections();
        let blocks = &self.doc.body.blocks;
        let mut start = 0usize;
        for (index, (last, sec)) in sections.iter().enumerate() {
            let end = (*last + 1).min(blocks.len()).max(start);
            let next = sections.get(index + 1).map(|(_, s)| s);
            let continues = next.is_some_and(|n| n.start == SectionStart::Continuous);
            self.chain_end = if continues || next.is_none() {
                usize::MAX
            } else {
                end
            };
            // Word evens out the columns of a section that a continuous
            // break ends, and only of such a section.
            let balanced = next.is_some_and(|n| {
                n.start == SectionStart::Continuous
                    && !sec.direction.is_vertical()
                    && n.page == sec.page
                    && geometry(sec, self.doc.settings.gutter_at_top).cols.len() > 1
            });
            let snapshot = balanced.then(|| self.snapshot());
            self.begin_section(index, sec);
            if !self.place_range(blocks, start, end) {
                return;
            }
            if let Some(snapshot) = snapshot {
                self.balance(snapshot, index, sec, start..end);
            }
            start = end;
        }
        // What of the last notes did not fit goes on pages of its own.
        while !self.carry.is_empty() && self.pages.len() < MAX_PAGES {
            self.new_page();
        }
        self.place_endnotes();
    }

    /// Place blocks `start..end`; false when the page limit was reached.
    fn place_range(&mut self, blocks: &[Block], start: usize, end: usize) -> bool {
        for i in start..end {
            if self.pages.len() >= MAX_PAGES {
                return false;
            }
            self.place_block(blocks, i);
        }
        true
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            pages: self.pages.len(),
            last: self.pages.last().cloned(),
            frags: self.frags.len(),
            grids: self.grids.len(),
            outline: self.outline.len(),
            redirects: self.cx.redirects.len(),
            section: self.section,
            sec: self.sec.clone(),
            geom: self.geom.clone(),
            col: self.col,
            y: self.y,
            col_empty: self.col_empty,
            overflowed: self.overflowed,
            next_number: self.next_number,
            pending_start: self.pending_start,
            prev: self.prev.clone(),
            sections_pages: self.sections_pages.clone(),
            carry: self.carry.clone(),
            line_hint: self.line_hint,
        }
    }

    fn restore(&mut self, s: &Snapshot) {
        self.pages.truncate(s.pages);
        if let (Some(last), Some(page)) = (self.pages.last_mut(), &s.last) {
            *last = page.clone();
        }
        self.frags.truncate(s.frags);
        self.grids.truncate(s.grids);
        self.outline.truncate(s.outline);
        self.cx.redirects.truncate(s.redirects);
        self.section = s.section;
        self.sec = s.sec.clone();
        self.geom = s.geom.clone();
        self.col = s.col;
        self.y = s.y;
        self.col_empty = s.col_empty;
        self.overflowed = s.overflowed;
        self.next_number = s.next_number;
        self.pending_start = s.pending_start;
        self.prev = s.prev.clone();
        self.sections_pages = s.sections_pages.clone();
        self.carry = s.carry.clone();
        self.line_hint = s.line_hint;
    }

    /// Place a section again, from `snapshot`, with its columns on the last
    /// page no deeper than `height`; whether it still ends on that page.
    fn replace_section(
        &mut self,
        snapshot: &Snapshot,
        index: usize,
        sec: &Arc<Section>,
        range: &std::ops::Range<usize>,
        cap: Option<Cap>,
    ) -> bool {
        self.restore(snapshot);
        self.cap = cap;
        self.begin_section(index, sec);
        let blocks = &self.doc.body.blocks;
        let placed = self.place_range(blocks, range.start, range.end);
        self.cap = None;
        placed && cap.is_none_or(|c| self.pages.len() == c.page + 1)
    }

    /// The section just placed ends with a continuous break: lay its columns
    /// out again so that those on the last page are as even as lines allow.
    /// Starts from the depth the text would have if it were divided evenly
    /// and goes deeper until it fits; if nothing does, the section stays as
    /// it was.
    fn balance(
        &mut self,
        snapshot: Snapshot,
        index: usize,
        sec: &Arc<Section>,
        range: std::ops::Range<usize>,
    ) {
        let Some(page) = self.pages.last() else {
            return;
        };
        let Some(region) = page.regions.last() else {
            return;
        };
        let columns = region.cols.len();
        let top = region.top;
        let full = page.body_bottom - page.note_height - top;
        let total: f32 = region.fills.iter().map(|f| f - top).sum();
        if columns < 2 || total <= EPS || range.is_empty() {
            return;
        }
        let at = self.pages.len() - 1;
        let mut step = (self.line_hint * 0.5).max(1.0);
        let mut height = (total / columns as f32).max(step);
        let mut tries = 0;
        while height < full - EPS && tries < 10 {
            let cap = Cap { page: at, height };
            if self.replace_section(&snapshot, index, sec, &range, Some(cap)) {
                return;
            }
            tries += 1;
            height += step;
            // Each try places the whole section again: when a few lines'
            // worth did not do, take bigger steps.
            if tries >= 3 {
                step *= 2.0;
            }
        }
        // Not even: the way it was.
        self.replace_section(&snapshot, index, sec, &range, None);
    }

    fn page(&mut self) -> &mut PageState {
        self.pages
            .last_mut()
            .expect("a page exists once flow begins")
    }

    /// The bottom of the page's text, above the notes.
    fn real_bottom(&self) -> f32 {
        let page = self.pages.last().expect("page");
        page.body_bottom - page.note_height
    }

    /// Whether balancing holds the current column shallower than the page.
    fn capped(&self) -> bool {
        self.cap.is_some_and(|c| {
            self.pages.len() == c.page + 1 && self.col_bottom() < self.real_bottom()
        })
    }

    /// How far down the current column may be filled.
    fn col_bottom(&self) -> f32 {
        let real = self.real_bottom();
        match self.cap {
            Some(cap) if self.pages.len() == cap.page + 1 => {
                real.min(self.region().top + cap.height)
            }
            _ => real,
        }
    }

    fn region(&self) -> &Region {
        self.pages
            .last()
            .and_then(|p| p.regions.last())
            .expect("region")
    }

    fn col_rect(&self) -> (f32, f32) {
        let region = self.region();
        region.cols[self.col.min(region.cols.len() - 1)]
    }

    fn begin_section(&mut self, index: usize, sec: &Arc<Section>) {
        let first = self.pages.is_empty();
        self.section = index;
        self.sec = sec.clone();
        self.geom = geometry(sec, self.doc.settings.gutter_at_top);
        let (turn, upright) = crate::turned::turn_of(sec.direction);
        self.vsec = turn.is_turned().then(|| {
            let real = self.geom.clone();
            let origin = match turn {
                Turn::Cw => (real.width, 0.0),
                _ => (0.0, real.height),
            };
            self.geom = virtual_geom(sec, &real, turn);
            VSec {
                turn,
                upright,
                origin,
                real,
            }
        });
        self.cx.vsection = self.vsec.is_some();
        self.cx.grid = sec.grid.map(|g| pt(g.line_pitch)).filter(|p| *p > 0.0);
        self.cx.max_object = (self.geom.margin.height() * 0.95).max(1.0);
        self.sections_pages.push(0);
        self.pending_start = sec.page_number_start;
        let turn_now = self.vsec.as_ref().map(|v| v.turn);
        let same_size = self.pages.last().is_some_and(|p| {
            (p.width - self.geom.width).abs() < 0.5
                && (p.height - self.geom.height).abs() < 0.5
                && p.real.map(|r| r.turn) == turn_now
        });
        match sec.start {
            _ if first => self.new_page(),
            SectionStart::Continuous if same_size => {
                self.pending_start = None;
                let top = {
                    let region = self.region();
                    region.used_bottom.max(self.y)
                };
                let number = self.pages.last().map_or(1, |p| p.number);
                let geom = self.page_geom(number);
                let page = self.page();
                page.margin = geom.margin;
                page.regions
                    .push(Region::new(top, geom.cols, geom.separator));
                self.col = 0;
                self.y = top;
                self.col_empty = true;
                self.prev = None;
            }
            // A column of the page above is left to go on in: when there is
            // none (the section before is in its last column, or has only
            // one) the break is a page break.
            SectionStart::NextColumn
                if self.geom.cols.len() > 1
                    && same_size
                    && self.col + 1 < self.region().cols.len() =>
            {
                self.new_column_in_new_region()
            }
            SectionStart::EvenPage | SectionStart::OddPage => {
                let upcoming = self.pending_start.unwrap_or(self.next_number);
                let want_even = sec.start == SectionStart::EvenPage;
                if upcoming.is_multiple_of(2) != want_even {
                    let restart = self.pending_start.take();
                    self.new_page();
                    self.pending_start = restart;
                }
                self.new_page();
            }
            _ => self.new_page(),
        }
        // The page a section starts on takes this section's header and footer.
    }

    fn new_column_in_new_region(&mut self) {
        let top = self.region().used_bottom.max(self.y);
        let number = self.pages.last().map_or(1, |p| p.number);
        let geom = self.page_geom(number);
        let page = self.page();
        page.margin = geom.margin;
        page.regions
            .push(Region::new(top, geom.cols, geom.separator));
        self.col = 0;
        self.y = top;
        self.col_empty = true;
        self.prev = None;
    }

    fn marginal_stack(
        &mut self,
        which: Option<usize>,
        width: f32,
        values: &PageValues,
    ) -> Option<Stack> {
        let story = self.doc.marginals.get(which?)?;
        self.cx.page_values = Some(values.clone());
        let stack = self.cx.layout_stack(
            &story.blocks,
            &Paths::Story(StoryId::Marginal(which?)),
            width,
            0,
        );
        self.cx.page_values = None;
        Some(stack)
    }

    /// Which of a section's headers (or footers) a page shows.
    fn slot(&self, sec: &Section, number: u32, first: bool) -> MarginalSlot {
        if first && sec.title_page {
            MarginalSlot::First
        } else if self.doc.settings.even_and_odd_headers && number.is_multiple_of(2) {
            MarginalSlot::Even
        } else {
            MarginalSlot::Default
        }
    }

    fn pick(&self, set: &Marginals, number: u32, first: bool) -> Option<usize> {
        set.get(self.slot(&self.sec, number, first))
    }

    fn page_values(
        &self,
        number: u32,
        count: usize,
        section_pages: usize,
        sec: &Section,
    ) -> PageValues {
        PageValues {
            page: format_number(number, &sec.page_number_format),
            count: count.to_string(),
            section_pages: section_pages.to_string(),
        }
    }

    /// The geometry of the page that shows `number`: with mirrored margins
    /// the even pages have the left and right margins swapped (the parity is
    /// that of the number shown, which the even headers go by too).
    fn page_geom(&self, number: u32) -> Geom {
        if self.vsec.is_none() && self.doc.settings.mirror_margins && number.is_multiple_of(2) {
            self.geom
                .mirrored(&self.sec, self.doc.settings.gutter_at_top)
        } else {
            self.geom.clone()
        }
    }

    fn new_page(&mut self) {
        let number = self.pending_start.take().unwrap_or(self.next_number);
        self.next_number = number.wrapping_add(1).max(1);
        let sec = self.sec.clone();
        let geom = self.page_geom(number);
        let geom = &geom;
        let page_in_section = {
            let section = self.section;
            self.pages.iter().filter(|p| p.section == section).count()
        };
        let (width, height, margin) = (geom.width, geom.height, geom.margin);
        let text_w = margin.width();
        let first = page_in_section == 0;
        let header = self.pick(&sec.headers, number, first);
        let footer = self.pick(&sec.footers, number, first);
        let values = self.page_values(number, 1, 1, &sec);
        // On a page of a vertical section the headers and footers are put
        // on the real page when the layout is finished.
        let vertical = self.vsec.is_some();
        let header_stack = if vertical {
            None
        } else {
            self.marginal_stack(header, text_w, &values)
        };
        let footer_stack = if vertical {
            None
        } else {
            self.marginal_stack(footer, text_w, &values)
        };
        let real = self.vsec.as_ref().map(|v| RealPage {
            turn: v.turn,
            upright: v.upright,
            origin: v.origin,
            page: Rect::new(0.0, 0.0, v.real.width, v.real.height),
            margin: v.real.margin,
        });
        let header_height = header_stack.as_ref().map_or(0.0, |s| s.height);
        let footer_height = footer_stack.as_ref().map_or(0.0, |s| s.height);
        let m = &sec.margins;
        let mut body_top = margin.y0;
        if header_height > 0.0 {
            body_top = body_top.max(pt(m.header).max(0.0) + header_height);
        }
        let mut body_bottom = margin.y1;
        if footer_height > 0.0 {
            body_bottom = body_bottom.min(height - pt(m.footer).max(0.0) - footer_height);
        }
        // A page always has room for something.
        body_top = body_top.min(height * 0.8);
        body_bottom = body_bottom.max(body_top + 1.0);
        let cols = geom.cols.clone();
        let separator = geom.separator;
        self.pages.push(PageState {
            width,
            height,
            number,
            section: self.section,
            sec,
            layers: Layers::default(),
            regions: vec![Region::new(body_top, cols, separator)],
            margin,
            body_top,
            body_bottom,
            header_height,
            footer_height,
            header,
            footer,
            notes: Vec::new(),
            note_height: 0.0,
            obstructions: Vec::new(),
            wraps: Vec::new(),
            used: false,
            page_in_section,
            real,
        });
        self.y = body_top;
        self.col = 0;
        self.col_empty = true;
        self.prev = None;
        if let Some(count) = self.sections_pages.get_mut(self.section) {
            *count += 1;
        }
        self.place_carry();
    }

    /// The rest of notes that began on the page before goes at the bottom of
    /// this one, as much of it as leaves room for a line of text; what is
    /// left goes on to the next.
    fn place_carry(&mut self) {
        if self.carry.is_empty() {
            return;
        }
        let page = self.pages.last().expect("page");
        let capacity = page.body_bottom - page.body_top - NOTE_GAP - self.line_hint;
        let mut used = 0.0f32;
        let mut placed: Vec<NoteSlice> = Vec::new();
        let mut rest: Vec<NoteSlice> = Vec::new();
        let mut queue = std::mem::take(&mut self.carry).into_iter();
        for slice in queue.by_ref() {
            let room = capacity - used;
            let cut = cut_note(&slice.stack, slice.from, room);
            // Something always goes on a page, or nothing would ever end.
            let cut = if cut <= slice.from + EPS && placed.is_empty() {
                next_cut(&slice.stack, slice.from)
            } else {
                cut
            };
            if cut >= slice.to - EPS {
                used += slice.height();
                placed.push(slice);
                continue;
            }
            if cut > slice.from + EPS {
                let head = NoteSlice {
                    to: cut,
                    ..slice.clone()
                };
                placed.push(head);
                rest.push(NoteSlice { from: cut, ..slice });
            } else {
                rest.push(slice);
            }
            break;
        }
        rest.extend(queue);
        self.carry = rest;
        let page = self.pages.last_mut().expect("page");
        page.notes.extend(placed);
        self.recompute_note_height();
    }

    /// Move to the next column, or the next page after the last. `explicit`
    /// is for a break the document asked for: space before a paragraph is
    /// kept after one.
    fn advance(&mut self, explicit: bool) {
        let columns = self.region().cols.len();
        if self.col + 1 < columns {
            self.col += 1;
            self.y = self.region().top;
            self.col_empty = true;
            self.prev = None;
        } else {
            self.new_page();
        }
        self.overflowed = !explicit;
    }

    fn advance_page(&mut self) {
        let columns = self.region().cols.len();
        self.col = columns - 1;
        self.advance(true);
    }

    fn ec(&self, record: bool) -> EmitCtx {
        let page = self.pages.last().expect("page");
        let (x, w) = self.col_rect();
        EmitCtx {
            page: self.pages.len() - 1,
            page_rect: Rect::new(0.0, 0.0, page.width, page.height),
            margin: page.margin,
            column: Rect::new(x, page.body_top, x + w, page.body_bottom),
            bounds: None,
            repeat: false,
            record,
            depth: 0,
            clip: None,
            cell_end: false,
            real: page.real,
        }
    }

    fn place_block(&mut self, blocks: &[Block], i: usize) {
        match &blocks[i] {
            Block::Paragraph(p) => {
                let path = Some(Path::body(i));
                self.place_with_chain(blocks, i, path, p);
            }
            Block::Table(t) => self.place_table(Path::body(i), t),
        }
    }

    /// The height a keep-with-next chain starting at `i` needs: what must
    /// stay together on one page.
    fn chain_need(&mut self, blocks: &[Block], i: usize) -> f32 {
        let mut need = 0.0;
        let width = self.geom.shape_width;
        let mut prev: Option<Arc<Paragraph>> = None;
        let limit = self.chain_end.saturating_sub(i).min(12);
        for block in blocks.iter().skip(i).take(limit) {
            let Block::Paragraph(p) = block else {
                break;
            };
            let shaped = self.cx.shaped(p, Cx::text_width(p, width));
            let lines = shaped.lines();
            let show = self.cx.lay.marks;
            let space = prev
                .as_deref()
                .map_or(space_before(p, show), |q| gap(q, p, show));
            let all = shaped.paragraph.height();
            let unit = if p.props.keep_lines || lines.len() <= 4 {
                all
            } else {
                // The part that has to stay with what follows or comes before.
                lines.iter().take(2).map(|l| l.height).sum()
            };
            need += space + unit;
            if !p.props.keep_next {
                break;
            }
            prev = Some(p.clone());
        }
        need
    }

    fn place_with_chain(
        &mut self,
        blocks: &[Block],
        i: usize,
        path: Option<Path>,
        para: &Arc<Paragraph>,
    ) {
        // The last paragraph before a break to a new page has nothing to
        // stay with.
        if para.props.keep_next && !self.col_empty && i + 1 < self.chain_end {
            let need = self.chain_need(blocks, i);
            if self.y + need > self.col_bottom() + EPS
                && need <= self.col_bottom() - self.region().top
            {
                self.advance(false);
            }
        }
        self.place_paragraph(path, para, blocks.get(i + 1));
    }

    /// The lines of a paragraph that a page or column break is asked for
    /// at.
    /// The floating drawings (by index in `Shaped::floats`) anchored after
    /// the page break that ends the paragraph, when the paragraph mark does
    /// not get a line of its own after it: the text after the break is on the
    /// next page, and so is what is anchored there, though no line of the
    /// paragraph is.
    fn late_floats(shaped: &crate::shape::Shaped) -> Vec<usize> {
        let Some(&(at, Break::Page)) = shaped.breaks.last() else {
            return Vec::new();
        };
        let lines = shaped.paragraph.lines().len();
        if lines == 0 || shaped.paragraph.line_of(at) + 1 != lines {
            return Vec::new();
        }
        shaped
            .floats
            .iter()
            .enumerate()
            .filter(|(_, (offset, _, _))| {
                *offset > at && shaped.paragraph.caret(*offset).0 + 1 == lines
            })
            .map(|(n, _)| n)
            .collect()
    }

    fn break_lines_of(shaped: &crate::shape::Shaped) -> Vec<(usize, Break)> {
        shaped
            .breaks
            .iter()
            .map(|(offset, kind)| (shaped.paragraph.line_of(*offset), *kind))
            .collect()
    }

    /// The places text beside floating drawings keeps out of, for a
    /// paragraph whose text area starts at `x` and whose first line is at
    /// `y`, down to `bottom`; from the paragraph's top-left corner.
    fn wrap_obstacles(&self, x: f32, y: f32, bottom: f32) -> Vec<Obstacle> {
        let Some(page) = self.pages.last() else {
            return Vec::new();
        };
        let (col_x, col_w) = self.col_rect();
        let mut out: Vec<Obstacle> = Vec::new();
        for w in &page.wraps {
            let w_rect = w.rect;
            if w_rect.x0 < col_x + col_w && w_rect.x1 > col_x && w_rect.y0 < bottom && w_rect.y1 > y
            {
                let o = Obstacle {
                    rect: Rect::new(
                        w_rect.x0 - x,
                        w_rect.y0.max(y) - y,
                        w_rect.x1 - x,
                        w_rect.y1.min(bottom) - y,
                    ),
                    largest: w.largest,
                };
                if !out.contains(&o) {
                    out.push(o);
                }
            }
        }
        out.sort_by(|a, b| {
            let (a, b) = (a.rect, b.rect);
            (a.y0, a.x0, a.y1, a.x1)
                .partial_cmp(&(b.y0, b.x0, b.y1, b.x1))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        out
    }

    /// `plain` shaped to flow around the `obstacles` that matter to it: the
    /// ones it reaches, counting that going around them makes it longer.
    fn shaped_beside(
        &mut self,
        para: &Arc<Paragraph>,
        plain: &Arc<crate::shape::Shaped>,
        width: f32,
        obstacles: &[Obstacle],
        limit: f32,
    ) -> Arc<crate::shape::Shaped> {
        let mut reach = plain.paragraph.height();
        let mut result = plain.clone();
        for _ in 0..8 {
            let near: Vec<Obstacle> = obstacles
                .iter()
                .filter(|o| o.rect.y0 < reach - EPS)
                .copied()
                .collect();
            if near.is_empty() {
                return result;
            }
            result = self.cx.shaped_around(para, width, &near, limit);
            let height = result.paragraph.height();
            if height <= reach + EPS {
                return result;
            }
            reach = height;
        }
        result
    }

    fn obstruction(&self, top: f32, bottom: f32) -> Option<f32> {
        let page = self.pages.last()?;
        let (x, w) = self.col_rect();
        page.obstructions
            .iter()
            .filter(|o| {
                o.x0 < x + w
                    && o.x1 > x
                    && o.y0 < bottom - EPS
                    && o.y1 > top + EPS
                    && o.y1 > top + 0.5
            })
            .map(|o| o.y1)
            .fold(None, |best: Option<f32>, y| {
                Some(best.map_or(y, |b| b.max(y)))
            })
    }

    fn place_paragraph(&mut self, path: Option<Path>, para: &Arc<Paragraph>, next: Option<&Block>) {
        let props = &para.props;
        if props.page_break_before && self.pages.last().is_some_and(|p| p.used) {
            self.advance_page();
        }
        let text_width = Cx::text_width(para, self.geom.shape_width);
        // The paragraph as it is without anything beside it; where it goes
        // decides what flows around.
        let plain = self.cx.shaped(para, text_width);
        let mut shaped = plain.clone();
        let mut nlines = shaped.lines().len();
        self.line_hint = plain
            .lines()
            .iter()
            .map(|l| l.height)
            .fold(f32::INFINITY, f32::min)
            .clamp(1.0, 48.0);
        let show_hidden = self.cx.lay.marks;
        let (pad_top, pad_bottom) = pads(para, show_hidden);
        let next_para = next.and_then(Block::as_paragraph);
        let has_box = props.borders.iter().any(Option::is_some) || props.shading.is_some();
        let same = |a: &Paragraph, b: &Paragraph| {
            a.props.borders == b.props.borders
                && a.props.shading == b.props.shading
                && a.props.indent_left == b.props.indent_left
                && a.props.indent_right == b.props.indent_right
        };
        let next_joined = has_box && next_para.is_some_and(|n| same(para, n));
        let mut break_lines = Self::break_lines_of(&shaped);
        let late = Self::late_floats(&plain);
        // Where floating drawings go, worked out once where the paragraph
        // starts; text keeps clear of them.
        let mut fixed: Vec<(usize, Rect)> = Vec::new();
        let mut fixed_on: Option<(usize, usize, usize)> = None;
        let mut line = 0;
        let mut first_fragment = true;
        let mut guard = 0;
        loop {
            guard += 1;
            if self.pages.len() >= MAX_PAGES {
                break;
            }
            // Something keeps pushing the text away: put what is left down.
            let mut force = guard > nlines * 4 + 64;
            let (col_x, col_w) = self.col_rect();
            let joined = has_box
                && self.prev.as_deref().is_some_and(|p| {
                    (p.props.borders.iter().any(Option::is_some) || p.props.shading.is_some())
                        && same(p, para)
                });
            let base_space = match &self.prev {
                Some(prev) => gap(prev, para, show_hidden),
                None => space_before(para, show_hidden),
            };
            let space = if line > 0 || (self.col_empty && self.overflowed && self.prev.is_none()) {
                0.0
            } else {
                base_space
            };
            let top_pad = if line == 0 && !joined { pad_top } else { 0.0 };
            let bottom_edge = self.col_bottom();
            let y0 = self.y + space + top_pad;
            if line == 0 && !plain.floats.is_empty() {
                let page_index = self.pages.len() - 1;
                if fixed_on.map(|(p, _, _)| p) != Some(page_index) {
                    if let Some((p, len, wraps)) = fixed_on
                        && let Some(page) = self.pages.get_mut(p)
                    {
                        page.obstructions.truncate(len);
                        page.wraps.truncate(wraps);
                    }
                    fixed_on = Some((
                        page_index,
                        self.pages[page_index].obstructions.len(),
                        self.pages[page_index].wraps.len(),
                    ));
                    fixed.clear();
                    let ec = self.ec(false);
                    let origin_y = y0 - plain.lines()[0].top;
                    let origin_x = col_x + pt(props.indent_left);
                    for (n, (offset, drawing, _)) in plain.floats.iter().enumerate() {
                        if late.contains(&n) {
                            continue;
                        }
                        let Some(float) = drawing.float else {
                            continue;
                        };
                        let (li, caret_x) = plain.paragraph.caret(*offset);
                        let b = &plain.lines()[li];
                        let rect = self.cx.float_rect(
                            drawing,
                            &float,
                            &ec,
                            (
                                origin_x + caret_x,
                                origin_y + b.top,
                                origin_y + b.top + b.height,
                            ),
                            origin_y,
                            origin_y + plain.paragraph.height(),
                        );
                        fixed.push((n, rect));
                        if let Some(clear) = Clearance::new(rect, &float) {
                            let column = self.col_rect();
                            self.pages[page_index].keep_clear(&clear, column);
                        }
                    }
                }
            }
            // Text beside floating drawings: shaped for where it is going
            // to be, so only when it is at its start (what is on the page
            // above it, and below it, is known then).
            if line == 0 {
                let crowded = self.pages.last().is_some_and(|p| !p.wraps.is_empty());
                let obstacles = if crowded {
                    let origin_x = col_x + pt(props.indent_left);
                    self.wrap_obstacles(origin_x, y0, bottom_edge)
                } else {
                    Vec::new()
                };
                if obstacles.is_empty() {
                    if !Arc::ptr_eq(&shaped, &plain) {
                        shaped = plain.clone();
                    }
                } else {
                    // A line that would end below the bottom goes to the
                    // next page, where nothing of this page is beside it.
                    shaped =
                        self.shaped_beside(para, &plain, text_width, &obstacles, bottom_edge - y0);
                }
                nlines = shaped.lines().len();
                break_lines = Self::break_lines_of(&shaped);
                force = guard > nlines * 4 + 64;
            }
            let lines = shaped.lines();
            let origin_y = if line == 0 { y0 } else { y0 - lines[line].top };
            let mut k = 0usize;
            let mut pending: Vec<Pend> = Vec::new();
            let mut pending_height = 0.0f32;
            let mut bump: Option<f32> = None;
            let mut explicit: Option<Break> = None;
            if force {
                k = nlines - line;
            }
            for j in if force { nlines..nlines } else { line..nlines } {
                let h = lines[j].height;
                let j_top = origin_y + lines[j].top;
                if let Some(b) = self.obstruction(j_top, j_top + h) {
                    // A bump past the bottom of an empty column would only
                    // move the problem to the next page.
                    if !(b > bottom_edge && self.col_empty && k == 0) {
                        bump = Some(b);
                        break;
                    }
                }
                let ids: Vec<i32> = pending.iter().map(|p| p.slice.id).collect();
                let new_notes = self.notes_of_line(&shaped, j, &ids);
                let pad = if j + 1 == nlines && !next_joined {
                    pad_bottom
                } else {
                    0.0
                };
                // What is left for the notes of this line once it is on.
                // Notes go at the bottom of the page, whatever depth the
                // column is held to.
                let room = self.real_bottom() - pending_height - (j_top + h + pad);
                let mut fits = room >= -EPS && j_top + h + pad <= bottom_edge + EPS;
                let mut shown: Vec<NoteSlice> = Vec::new();
                let mut later: Vec<NoteSlice> = Vec::new();
                let mut used_room = 0.0f32;
                if !new_notes.is_empty() {
                    // A note that is going on to the next page keeps what
                    // comes after it there.
                    fits &= self.carry.is_empty() && pending.iter().all(|p| p.carry.is_empty());
                    if self.pages.last().is_some_and(|p| p.notes.is_empty()) && pending.is_empty() {
                        used_room += NOTE_GAP;
                    }
                }
                if fits {
                    for (id, stack) in new_notes {
                        if !later.is_empty() {
                            later.push(NoteSlice::whole(id, stack));
                            continue;
                        }
                        let cut = cut_note(&stack, 0.0, room - used_room);
                        if cut >= stack.height - EPS {
                            used_room += stack.height;
                            shown.push(NoteSlice::whole(id, stack));
                        } else if cut > EPS {
                            // The first lines of a note that goes on over
                            // the page.
                            let to = stack.height;
                            used_room += cut;
                            shown.push(NoteSlice {
                                id,
                                stack: stack.clone(),
                                from: 0.0,
                                to: cut,
                            });
                            later.push(NoteSlice {
                                id,
                                stack,
                                from: cut,
                                to,
                            });
                        } else {
                            // Not even its first line: the line is for the
                            // next page, and its notes with it.
                            fits = false;
                            break;
                        }
                    }
                }
                if fits {
                    k += 1;
                    pending_height += used_room;
                    let count = shown.len();
                    for (n, slice) in shown.into_iter().enumerate() {
                        let carry = if n + 1 == count {
                            std::mem::take(&mut later)
                        } else {
                            Vec::new()
                        };
                        pending.push(Pend {
                            line: j,
                            slice,
                            carry,
                        });
                    }
                } else {
                    break;
                }
                if let Some((_, kind)) = break_lines.iter().find(|(l, _)| *l == j) {
                    explicit = Some(*kind);
                    break;
                }
            }
            let fit = k;
            let remaining = nlines - line;
            if k < remaining && explicit.is_none() && bump.is_none() {
                if props.keep_lines && line == 0 && !self.col_empty {
                    k = 0;
                } else if props.widow_control {
                    if remaining - k < 2 {
                        k = remaining.saturating_sub(2);
                    }
                    if line == 0 && k < 2 && remaining >= 2 {
                        k = 0;
                    }
                }
                if k == 0 && self.col_empty && self.prev.is_none() && !self.capped() {
                    k = fit.max(1).min(remaining);
                }
            }
            if k == 0
                && bump.is_none()
                && fit == 0
                && self.col_empty
                && self.prev.is_none()
                && !self.capped()
            {
                k = 1;
            }
            // A line that had to be put down where it does not fit has its
            // notes there all the same.
            for j in line..line + k {
                if pending.iter().any(|p| p.line == j) {
                    continue;
                }
                let ids: Vec<i32> = pending.iter().map(|p| p.slice.id).collect();
                for (id, stack) in self.notes_of_line(&shaped, j, &ids) {
                    pending.push(Pend {
                        line: j,
                        slice: NoteSlice::whole(id, stack),
                        carry: Vec::new(),
                    });
                }
            }
            // The notes of the lines that stay go on the page.
            for p in pending {
                if p.line < line + k {
                    self.pages.last_mut().expect("page").notes.push(p.slice);
                    self.carry.extend(p.carry);
                }
            }
            self.recompute_note_height();
            if k == 0 {
                if let Some(b) = bump {
                    // Text goes below the drawing in the way.
                    self.y = (b - space - top_pad).max(self.y + EPS);
                    let page_bottom = self.col_bottom();
                    if self.y > page_bottom + EPS {
                        self.advance(false);
                    }
                    continue;
                }
                self.advance(false);
                continue;
            }
            // Put lines `line..line + k` on the page.
            let (x, _) = (col_x, col_w);
            let bx = has_box.then(|| ParaBox {
                borders: props.borders,
                between: props.border_between,
                shading: props.shading,
                join_prev: joined,
                join_next: next_joined,
                gap_prev: base_space,
                gap_next: next_para.map_or(0.0, |n| gap(para, n, show_hidden)),
            });
            let entry = ParaEntry {
                para: para.clone(),
                shaped: shaped.clone(),
                path: path.clone(),
                x: x + pt(props.indent_left),
                top: 0.0,
                bx,
                floats: if line == 0 { fixed.clone() } else { Vec::new() },
                deferred: late.clone(),
            };
            let ec = self.ec(path.is_some());
            let end_line = line + k;
            let mut layers = std::mem::take(&mut self.pages.last_mut().expect("page").layers);
            let clear: Vec<Clearance> = {
                let mut out = Out {
                    layers: &mut layers,
                    frags: &mut self.frags,
                    grids: &mut self.grids,
                };
                self.cx.emit_para(
                    &entry,
                    line..end_line,
                    x + pt(props.indent_left),
                    origin_y,
                    &ec,
                    &mut out,
                )
            };
            let bottom = origin_y + lines[end_line - 1].top + lines[end_line - 1].height;
            let last = end_line == nlines;
            let end_y = bottom
                + if last && !next_joined {
                    pad_bottom
                } else {
                    0.0
                };
            let column = self.col_rect();
            {
                let page = self.pages.last_mut().expect("page");
                page.layers = layers;
                page.used = true;
                for c in &clear {
                    page.keep_clear(c, column);
                }
                let col = self.col;
                let region = page.regions.last_mut().expect("region");
                region.fill(col, end_y);
            }
            if first_fragment
                && let Some(level) = props.outline_level
                && let Some(p) = &path
                && p.story.is_body()
            {
                let page_index = self.pages.len() - 1;
                self.outline.push(OutlineEntry {
                    level,
                    text: outline_text(para),
                    pos: Pos::new(p.clone(), 0),
                    page: page_index,
                });
            }
            first_fragment = false;
            self.y = end_y;
            self.col_empty = false;
            self.overflowed = false;
            self.prev = last.then(|| para.clone());
            line = end_line;
            if let Some(kind) = explicit {
                // A page break goes to the next page, even from the first
                // of several columns; a column break to the next column.
                if kind == Break::Page {
                    self.advance_page();
                    if line >= nlines && !late.is_empty() {
                        self.place_late_floats(&entry, pt(props.indent_left));
                    }
                } else {
                    self.advance(true);
                }
                if line >= nlines {
                    break;
                }
            } else if line < nlines {
                // Stopped for a drawing in the way: go on below it, in the
                // same column.
                if bump.is_none() {
                    self.advance(false);
                }
            } else {
                break;
            }
        }
        if nlines == 0 {
            self.prev = Some(para.clone());
        }
    }

    /// The drawings anchored after the page break that ended a paragraph,
    /// at the top of the page that has just been started.
    fn place_late_floats(&mut self, entry: &ParaEntry, indent: f32) {
        if self.pages.is_empty() {
            return;
        }
        let (col_x, _) = self.col_rect();
        let ec = self.ec(entry.path.is_some());
        let mut layers = std::mem::take(&mut self.pages.last_mut().expect("page").layers);
        let clear = {
            let mut out = Out {
                layers: &mut layers,
                frags: &mut self.frags,
                grids: &mut self.grids,
            };
            self.cx
                .emit_late_floats(entry, col_x + indent, self.y, &ec, &mut out)
        };
        let column = self.col_rect();
        let page = self.pages.last_mut().expect("page");
        page.layers = layers;
        page.used = true;
        for c in &clear {
            page.keep_clear(c, column);
        }
    }

    fn recompute_note_height(&mut self) {
        let page = self.pages.last_mut().expect("page");
        let sum: f32 = page.notes.iter().map(NoteSlice::height).sum();
        page.note_height = if page.notes.is_empty() {
            0.0
        } else {
            sum + NOTE_GAP
        };
    }

    /// The notes referenced in line `j` that are not on the page yet.
    fn notes_of_line(
        &mut self,
        shaped: &crate::shape::Shaped,
        j: usize,
        pending: &[i32],
    ) -> Vec<(i32, Arc<Stack>)> {
        let mut out = Vec::new();
        if shaped.notes.is_empty() {
            return out;
        }
        for (offset, id, end) in &shaped.notes {
            if *end || shaped.paragraph.line_of(*offset) != j {
                continue;
            }
            let on_page = self
                .pages
                .last()
                .is_some_and(|p| p.notes.iter().any(|n| n.id == *id));
            if on_page || pending.contains(id) || out.iter().any(|(n, _)| n == id) {
                continue;
            }
            let Some(note) = self.doc.footnotes.notes.iter().find(|n| n.id == *id) else {
                continue;
            };
            let width = self.pages.last().map_or(1.0, |p| p.margin.width());
            let stack = self.cx.layout_stack(
                &note.blocks,
                &Paths::Story(StoryId::Footnote(*id)),
                width,
                0,
            );
            out.push((*id, Arc::new(stack)));
        }
        out
    }

    fn place_table(&mut self, path: Path, table: &Arc<Table>) {
        let (col_x, col_w) = self.col_rect();
        if let Some(prev) = self.prev.take()
            && !self.col_empty
        {
            self.y += pt(prev.props.space_after.max(0));
        }
        let layout = self.cx.layout_table(table, Some(&path), col_w, 0);
        let ox = col_x + layout.x;
        let nrows = layout.rows.len();
        let header_rows = layout.header_rows().min(nrows.saturating_sub(1));
        let mut batch: Vec<Slice> = Vec::new();
        let mut batch_y = self.y;
        let mut r = 0;
        let mut c0 = 0.0f32;
        let mut guard = 0usize;
        while r < nrows {
            guard += 1;
            if guard > (nrows + 1) * 100_000 || self.pages.len() >= MAX_PAGES {
                break;
            }
            let row = &layout.rows[r];
            let remaining = row.height - c0;
            let avail = self.col_bottom() - self.y;
            if remaining <= avail + EPS {
                batch.push(Slice {
                    row: r,
                    c0,
                    c1: row.height,
                    repeat: false,
                });
                self.y += remaining;
                self.col_empty = false;
                self.overflowed = false;
                r += 1;
                c0 = 0.0;
                continue;
            }
            let at_top = self.col_empty && batch.iter().all(|s| s.repeat);
            let capacity = self.col_bottom() - self.region().top;
            let target = c0 + avail.max(0.0);
            let c1 = layout.cut(r, c0, target);
            // A row that may be split goes on as far as a line of its cells
            // fits; one that may not, or of which no line fits, moves whole.
            let splits = !row.cant_split && c1 <= target + EPS && c1 > c0 + EPS;
            if c0 == 0.0 && !at_top && row.height <= capacity && !splits {
                self.flush_rows(&layout, &mut batch, ox, batch_y);
                self.advance(false);
                batch_y = self.y;
                self.repeat_headers(&layout, header_rows, r, &mut batch);
                continue;
            }
            if !at_top && (avail <= EPS || c1 <= c0 + EPS) {
                self.flush_rows(&layout, &mut batch, ox, batch_y);
                self.advance(false);
                batch_y = self.y;
                self.repeat_headers(&layout, header_rows, r, &mut batch);
                continue;
            }
            let c1 = c1.max(c0 + EPS.min(row.height - c0)).min(row.height);
            batch.push(Slice {
                row: r,
                c0,
                c1,
                repeat: false,
            });
            self.y += c1 - c0;
            self.col_empty = false;
            self.overflowed = false;
            if c1 >= row.height - EPS {
                r += 1;
                c0 = 0.0;
            } else {
                c0 = c1;
                self.flush_rows(&layout, &mut batch, ox, batch_y);
                self.advance(false);
                batch_y = self.y;
                self.repeat_headers(&layout, header_rows, r, &mut batch);
            }
        }
        self.flush_rows(&layout, &mut batch, ox, batch_y);
        self.prev = None;
    }

    /// At the top of a page a table continues on: its header rows again.
    fn repeat_headers(
        &mut self,
        layout: &TableLayout,
        header_rows: usize,
        next_row: usize,
        batch: &mut Vec<Slice>,
    ) {
        if next_row < header_rows || header_rows == 0 {
            return;
        }
        for (h, row) in layout.rows.iter().enumerate().take(header_rows) {
            batch.push(Slice {
                row: h,
                c0: 0.0,
                c1: row.height,
                repeat: true,
            });
            self.y += row.height;
        }
    }

    fn flush_rows(&mut self, layout: &TableLayout, batch: &mut Vec<Slice>, ox: f32, y: f32) {
        if batch.is_empty() {
            return;
        }
        let ec = self.ec(true);
        let mut layers = std::mem::take(&mut self.pages.last_mut().expect("page").layers);
        let height = {
            let mut out = Out {
                layers: &mut layers,
                frags: &mut self.frags,
                grids: &mut self.grids,
            };
            self.cx.emit_row_slices(layout, batch, ox, y, &ec, &mut out)
        };
        let col = self.col;
        let page = self.pages.last_mut().expect("page");
        page.layers = layers;
        page.used = true;
        let region = page.regions.last_mut().expect("region");
        region.fill(col, y + height);
        batch.clear();
    }

    fn place_endnotes(&mut self) {
        if self.cx.notes.end.is_empty() || self.pages.is_empty() {
            return;
        }
        let mut order: Vec<(u32, i32)> =
            self.cx.notes.end.iter().map(|(id, n)| (*n, *id)).collect();
        order.sort();
        // A short rule, then the notes.
        let (col_x, col_w) = self.col_rect();
        if self.y + 12.0 > self.col_bottom() {
            self.advance(false);
        }
        let y = self.y + 6.0;
        let width = (col_w / 3.0).min(144.0);
        let page = self.page();
        page.layers.rules.push(Item::Rule {
            from: (col_x, y),
            to: (col_x + width, y),
            width: 0.5,
            color: [0, 0, 0, 255],
            style: RuleStyle::Single,
        });
        self.y = y + 6.0;
        self.prev = None;
        for (_, id) in order {
            let Some(note) = self.doc.endnotes.notes.iter().find(|n| n.id == id) else {
                continue;
            };
            for (i, block) in note.blocks.iter().enumerate() {
                match block {
                    Block::Paragraph(p) => {
                        let path = Some(Path::in_story(StoryId::Endnote(id), i));
                        self.place_with_chain(&note.blocks, i, path, p)
                    }
                    Block::Table(_) => {}
                }
            }
        }
    }

    /// Headers, footers, footnotes and column separators, now that the
    /// numbers of pages are known; then the pages.
    /// Put the header and footer of a page on it: `x0` is the left edge of
    /// the text, `height` the page's height.
    #[allow(clippy::too_many_arguments)]
    fn emit_marginals(
        &mut self,
        header: &Option<Stack>,
        footer: &Option<Stack>,
        sec: &Section,
        x0: f32,
        height: f32,
        ec: &EmitCtx,
        out: &mut Out<'_>,
    ) {
        if let Some(stack) = header {
            let y = pt(sec.margins.header).max(0.0);
            self.cx
                .emit_stack(stack, x0, y, f32::NEG_INFINITY, f32::INFINITY, ec, out);
        }
        if let Some(stack) = footer {
            let y = height - pt(sec.margins.footer).max(0.0) - stack.height;
            self.cx
                .emit_stack(stack, x0, y, f32::NEG_INFINITY, f32::INFINITY, ec, out);
        }
    }

    /// Put the notes of a page, with their separator, and the rules between
    /// its columns, on it.
    fn emit_notes_and_rules(
        &mut self,
        state: &PageState,
        width: f32,
        ec: &EmitCtx,
        out: &mut Out<'_>,
    ) {
        if !state.notes.is_empty() {
            let total = state.note_height;
            let mut y = state.body_bottom - total + NOTE_GAP;
            let rule_y = y - NOTE_GAP / 2.0;
            out.layers.rules.push(Item::Rule {
                from: (state.margin.x0, rule_y),
                to: (state.margin.x0 + (width / 3.0).min(144.0), rule_y),
                width: 0.5,
                color: [0, 0, 0, 255],
                style: RuleStyle::Single,
            });
            for note in &state.notes {
                let from = if note.from <= 0.0 {
                    f32::NEG_INFINITY
                } else {
                    note.from
                };
                let to = if note.is_whole() || note.to >= note.stack.height - EPS {
                    f32::INFINITY
                } else {
                    note.to
                };
                self.cx
                    .emit_stack(&note.stack, state.margin.x0, y, from, to, ec, out);
                y += note.height();
            }
        }
        for region in &state.regions {
            if region.separator && region.cols.len() > 1 {
                for pair in region.cols.windows(2) {
                    let x = (pair[0].0 + pair[0].1 + pair[1].0) / 2.0;
                    out.layers.rules.push(Item::Rule {
                        from: (x, region.top),
                        to: (x, region.used_bottom.max(region.top + 1.0)),
                        width: 0.5,
                        color: [0, 0, 0, 255],
                        style: RuleStyle::Single,
                    });
                }
            }
        }
    }

    fn finish(mut self) -> Layout {
        if self.pages.is_empty() {
            self.new_page();
        }
        let count = self.pages.len();
        let section_pages = self.sections_pages.clone();
        let sections = self.doc.sections();
        let mut pages = Vec::with_capacity(count);
        let mut infos = Vec::with_capacity(count);
        let mut marginal_frags = Vec::new();
        let mut marginal_grids = Vec::new();
        let states = std::mem::take(&mut self.pages);
        for (index, mut state) in states.into_iter().enumerate() {
            let sec = state.sec.clone();
            let label = format_number(state.number, &sec.page_number_format);
            let values = self.page_values(
                state.number,
                count,
                section_pages.get(state.section).copied().unwrap_or(1),
                &sec,
            );
            let width = state.margin.width();
            let page_rect = Rect::new(0.0, 0.0, state.width, state.height);
            // Headers, footers and notes are pointed at too: their paragraphs
            // are recorded with paths that name their story.
            let ec = EmitCtx {
                page: index,
                page_rect,
                margin: state.margin,
                column: state.margin,
                bounds: None,
                repeat: false,
                record: true,
                depth: 0,
                clip: None,
                cell_end: false,
                real: None,
            };
            // The page as printed: a vertical section's page is turned onto
            // it.
            let (page_w, page_h, page_margin) = match &state.real {
                Some(real) => (real.page.width(), real.page.height(), real.margin),
                None => (state.width, state.height, state.margin),
            };
            infos.push(PageInfo {
                section: state.section,
                header: state.header,
                footer: state.footer,
                slot: self.slot(&sec, state.number, state.page_in_section == 0),
                header_area: match &state.real {
                    Some(_) => Rect::new(0.0, 0.0, page_w, page_margin.y0),
                    None => Rect::new(0.0, 0.0, state.width, state.body_top),
                },
                footer_area: match &state.real {
                    Some(_) => Rect::new(0.0, page_margin.y1, page_w, page_h),
                    None => Rect::new(0.0, state.body_bottom, state.width, state.height),
                },
                margin: page_margin,
            });
            self.cx.grid = sections
                .get(state.section)
                .and_then(|(_, s)| s.grid)
                .map(|g| pt(g.line_pitch))
                .filter(|p| *p > 0.0);
            let marginal_width = page_margin.width();
            let header = self.marginal_stack(state.header, marginal_width, &values);
            let footer = self.marginal_stack(state.footer, marginal_width, &values);
            let mut layers = std::mem::take(&mut state.layers);
            // Text that does not fill the page sits in the middle or at the
            // bottom, if the section says so.
            let used = state
                .regions
                .iter()
                .map(|r| r.used_bottom)
                .fold(state.body_top, f32::max);
            let room = state.body_bottom - state.note_height - used;
            let dy = match sec.vertical_align {
                aster_writer::CellAlign::Top => 0.0,
                aster_writer::CellAlign::Center => room / 2.0,
                aster_writer::CellAlign::Bottom => room,
            };
            if dy > 0.5 {
                for layer in [
                    &mut layers.shade,
                    &mut layers.behind,
                    &mut layers.body,
                    &mut layers.rules,
                    &mut layers.front,
                ] {
                    layer.iter_mut().for_each(|item| item.shift(dy));
                }
                for frag in self.frags.iter_mut().filter(|f| f.page == index) {
                    frag.y += dy;
                    frag.bounds = frag.bounds.shifted(dy);
                    frag.clip = frag.clip.map(|clip| clip.shifted(dy));
                }
                for grid in self.grids.iter_mut().filter(|g| g.page == index) {
                    for row in &mut grid.rows {
                        row.top += dy;
                        row.bottom += dy;
                    }
                }
            }
            if let Some(real) = state.real {
                // A vertical section's page: what it holds is turned onto
                // the real page, the headers and footers are put on it as
                // they are.
                let frags_from = marginal_frags.len();
                let grids_from = marginal_grids.len();
                {
                    let mut out = Out {
                        layers: &mut layers,
                        frags: &mut marginal_frags,
                        grids: &mut marginal_grids,
                    };
                    self.emit_notes_and_rules(&state, width, &ec, &mut out);
                }
                layers = crate::turned::turn_layers(layers, &real);
                for frag in self.frags.iter_mut().filter(|f| f.page == index) {
                    crate::turned::turn_frag(frag, real.turn, real.origin);
                }
                for frag in &mut marginal_frags[frags_from..] {
                    crate::turned::turn_frag(frag, real.turn, real.origin);
                }
                // Where the lines of a table are is not recorded on these
                // pages.
                self.grids.retain(|g| g.page != index);
                marginal_grids.truncate(grids_from);
                let real_ec = EmitCtx {
                    page_rect: real.page,
                    margin: real.margin,
                    column: real.margin,
                    ..ec
                };
                let mut out = Out {
                    layers: &mut layers,
                    frags: &mut marginal_frags,
                    grids: &mut marginal_grids,
                };
                self.emit_marginals(
                    &header,
                    &footer,
                    &sec,
                    real.margin.x0,
                    real.page.height(),
                    &real_ec,
                    &mut out,
                );
            } else {
                let mut out = Out {
                    layers: &mut layers,
                    frags: &mut marginal_frags,
                    grids: &mut marginal_grids,
                };
                self.emit_marginals(
                    &header,
                    &footer,
                    &sec,
                    state.margin.x0,
                    state.height,
                    &ec,
                    &mut out,
                );
                self.emit_notes_and_rules(&state, width, &ec, &mut out);
            }
            if let Some(borders) = &sec.page_borders {
                crate::page_border::emit(
                    borders,
                    state.width,
                    state.height,
                    state.margin,
                    state.page_in_section == 0,
                    &mut layers.behind,
                );
            }
            let _ = (
                state.header_height,
                state.footer_height,
                state.page_in_section,
                emu_pt(0),
            );
            pages.push(Page {
                width: page_w,
                height: page_h,
                number: state.number,
                label,
                section: state.section,
                items: layers.into_items(),
            });
        }
        let redirects = std::mem::take(&mut self.cx.redirects);
        // After the body's, so that reading order within a story holds.
        self.frags.append(&mut marginal_frags);
        self.grids.append(&mut marginal_grids);
        Layout::new(pages, self.frags, self.outline, redirects)
            .with_page_info(infos)
            .with_grids(self.grids)
    }
}

#[allow(dead_code)]
fn _unused(_: Break) {}
