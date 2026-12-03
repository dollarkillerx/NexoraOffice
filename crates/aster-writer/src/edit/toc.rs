//! Tables of contents: finding the ones a file has, building their entries
//! from the headings, inserting one and updating one.
//!
//! **What a table of contents is in the model.** A complex field whose code
//! starts with `TOC`. Its begin, code, separate and end are markers
//! ([`Annotation::FieldBegin`], [`Annotation::FieldCode`],
//! [`Annotation::FieldSeparate`], [`Annotation::FieldEnd`]); between the
//! separate and the end are its result, ordinary paragraphs (the entries).
//! [`Document::tocs`] lists the ones in the body and its table cells.
//!
//! **Entries.** [`toc_entries`] makes one entry for every paragraph of the
//! body, in reading order (table cells included, text boxes not), that has
//! an outline level within the levels asked for and some visible text
//! (hidden text, notes, drawings and deleted text are not part of it) and
//! that is not itself in a table of contents. The level is 1 for the top
//! outline level. A numbered heading's entry has the number as the
//! document shows it ([`Paragraph::label`]). The page of each entry is not
//! known here, layout knows it: the caller sets [`TocEntry::page`] to the
//! label the page shows and passes the entries on.
//!
//! **Written as Word writes it**, so that Word's "update field" works on
//! the result. The first entry paragraph begins with the begin, the code
//! (` TOC \o "1-3" \h \z \u `) and the separate; the field ends with the end
//! marker in a final empty paragraph after the last entry. Each entry is a
//! paragraph of the style `TOC 1` to `TOC 9` when the document has them (by
//! id `TOC1`, or by the built-in name `toc 1`); otherwise it is formatted
//! directly: a left indent of 11 points for each level and a right tab stop
//! with a dot leader at the text width. An entry is one hyperlink to the
//! hidden bookmark `_Toc…` around its heading's text, with the text, a tab
//! and a `PAGEREF` field with the page. A heading that already has a
//! `_Toc…` bookmark keeps it.
//!
//! **Updating** a table of contents, one of a file or one made here, builds
//! its entries again: the code stays, the paragraphs of the entries are made
//! anew in the style the old ones had for each level (an entry of a level
//! the old table had no entry for is made as above). The levels are those
//! of the `\o` switch (1 to 9 for `\u` alone, otherwise 1 to 3). Without
//! `\h` the entries are not links and have no bookmark made. A code with a
//! switch that changes what is collected (`\t`, `\b`, `\c`, `\f`, `\a`,
//! `\l`) is not rebuilt: [`TocError::NotSupported`].
//!
//! Inserting and updating are plain edits: they are not recorded as tracked
//! changes, whatever the setting.

use std::collections::HashMap;
use std::ops::RangeInclusive;
use std::sync::Arc;

use super::bookmark::{max_bookmark_id, put_markers};
use super::{cell_layer_of, split_raw, style_base};
use crate::track::Annotation;
use crate::{
    Block, Document, Inline, Link, ParaProps, Paragraph, Path, Pos, Run, RunLook, StoryId,
    StyleKind, StyleSheet, TabAlign, TabLeader, TabStop, Twips,
};

/// The deepest level a table of contents has.
pub const MAX_LEVEL: u8 = 9;

/// The levels of a new table of contents.
pub const DEFAULT_LEVELS: RangeInclusive<u8> = 1..=3;

/// The code of a table of contents made here, for levels `levels`.
fn instruction_for(levels: &RangeInclusive<u8>) -> String {
    format!(
        " TOC \\o \"{}-{}\" \\h \\z \\u ",
        levels.start(),
        levels.end()
    )
}

/// Why a table of contents was not made or updated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TocError {
    /// No paragraph has an outline level within the levels asked for.
    NoHeadings,
    /// The field's code has a switch that changes what is collected
    /// (`\t`, `\b`, `\c`, `\f`, `\a`, `\l`): the table is left as it is.
    NotSupported(char),
    /// The field is not made of whole paragraphs (there is text before its
    /// start or after its end in the same paragraph, or a section ends in
    /// it): the table is left as it is.
    NotSupportedLayout,
    /// There is no table of contents at the place.
    NoToc,
    /// A table of contents goes in the body or its table cells only.
    NotInBody,
    /// The place is in a table of contents already.
    InsideToc,
}

/// A table of contents in the document.
#[derive(Clone, Debug, PartialEq)]
pub struct Toc {
    pub story: StoryId,
    /// The paragraph that has the start of the field, and the one that has
    /// its end: blocks of one list (the body or one table cell), the table
    /// being everything from the first to the last.
    pub first: Path,
    pub last: Path,
    /// The field's code as the file has it, white space at the ends cut.
    pub instruction: String,
    /// The levels it asks for, 1 for the top outline level.
    pub levels: RangeInclusive<u8>,
    /// Its entries are links (`\h`).
    pub hyperlinks: bool,
    /// Where the three markers are: the index of the run in `first`, in the
    /// paragraph of the separate, and in `last`.
    begin_run: usize,
    separate: Option<(Path, usize)>,
    end_run: usize,
}

impl Toc {
    /// The paragraph or table at `path` is part of this table of contents.
    pub fn contains(&self, path: &Path) -> bool {
        if path.story != self.first.story {
            return false;
        }
        let n = self.first.steps.len();
        if path.steps.len() < n || path.steps[..n - 1] != self.first.steps[..n - 1] {
            return false;
        }
        let at = path.steps[n - 1];
        at >= self.first.steps[n - 1] && at <= self.last.steps[n - 1]
    }

    /// Whether the table can be rebuilt as far as its code goes.
    pub fn check(&self) -> Result<(), TocError> {
        match Switches::parse(&self.instruction).and_then(|s| s.unsupported) {
            Some(switch) => Err(TocError::NotSupported(switch)),
            None => Ok(()),
        }
    }
}

// ---------------------------------------------------------------------------
// The code of a field
// ---------------------------------------------------------------------------

/// What the switches of a `TOC` code say.
struct Switches {
    levels: RangeInclusive<u8>,
    hyperlinks: bool,
    /// The first switch that changes what is collected.
    unsupported: Option<char>,
    /// The levels that get no page numbers (`\n`).
    no_pages: Option<RangeInclusive<u8>>,
}

/// The words of a field code; a quoted word is one.
fn words(instruction: &str) -> Vec<(bool, String)> {
    let mut out = Vec::new();
    let mut chars = instruction.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
        } else if c == '"' {
            chars.next();
            let mut word = String::new();
            for c in chars.by_ref() {
                if c == '"' {
                    break;
                }
                word.push(c);
            }
            out.push((true, word));
        } else {
            let mut word = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() {
                    break;
                }
                word.push(c);
                chars.next();
            }
            out.push((false, word));
        }
    }
    out
}

/// `1-3`, `2` or `1–3` as levels, clamped to 1 to 9.
fn parse_levels(text: &str) -> Option<RangeInclusive<u8>> {
    let mut parts = text.split(['-', '\u{2013}']).map(str::trim);
    let from: u8 = parts.next()?.parse().ok()?;
    let to: u8 = match parts.next() {
        Some(to) => to.parse().ok()?,
        None => from,
    };
    let (from, to) = (from.min(to), from.max(to));
    let from = from.clamp(1, MAX_LEVEL);
    let to = to.clamp(1, MAX_LEVEL);
    Some(from..=to)
}

impl Switches {
    /// `None` when the code is not a `TOC` code.
    fn parse(instruction: &str) -> Option<Switches> {
        let words = words(instruction);
        let (first, rest) = words.split_first()?;
        if !first.1.eq_ignore_ascii_case("TOC") {
            return None;
        }
        let mut out = Switches {
            levels: DEFAULT_LEVELS,
            hyperlinks: false,
            unsupported: None,
            no_pages: None,
        };
        let mut outline = None;
        let mut utility = false;
        let mut i = 0;
        while i < rest.len() {
            let (quoted, word) = &rest[i];
            i += 1;
            if *quoted || !word.starts_with('\\') {
                continue;
            }
            let switch = word.chars().nth(1).map(|c| c.to_ascii_lowercase());
            // The argument is the rest of the word (`\n1-2`, `\o"1-3"`) or
            // the next word when that is not a switch.
            let attached = word
                .get(2..)
                .map(|a| a.trim_matches('"'))
                .filter(|a| !a.is_empty());
            let next = rest
                .get(i)
                .filter(|(quoted, w)| *quoted || !w.starts_with('\\'))
                .map(|(_, w)| w.as_str());
            let argument = attached.or(next);
            let take = usize::from(attached.is_none() && next.is_some());
            match switch {
                Some('o') => {
                    outline = argument.and_then(parse_levels);
                    i += take;
                }
                Some('u') => utility = true,
                Some('h') => out.hyperlinks = true,
                Some('n') => {
                    // No levels given: no page numbers at all.
                    out.no_pages = Some(match argument.and_then(parse_levels) {
                        Some(levels) => {
                            i += take;
                            levels
                        }
                        None => 1..=MAX_LEVEL,
                    });
                }
                Some(c @ ('t' | 'b' | 'c' | 'f' | 'a' | 'l')) => {
                    out.unsupported.get_or_insert(c);
                    i += take;
                }
                // `\p`, `\s` and `\d` take a word; the rest are flags.
                Some('p' | 's' | 'd') => i += take,
                _ => {}
            }
        }
        out.levels = outline.unwrap_or(if utility {
            1..=MAX_LEVEL
        } else {
            DEFAULT_LEVELS
        });
        Some(out)
    }
}

// ---------------------------------------------------------------------------
// Finding them
// ---------------------------------------------------------------------------

/// A field met while walking the paragraphs of one list of blocks.
struct Open {
    begin: (usize, usize),
    instruction: String,
    separate: Option<(usize, usize)>,
}

/// Fields nest this deep at most; deeper ones are not followed.
const MAX_FIELDS: usize = 64;

fn scan_blocks(blocks: &[Block], at: &Path, depth: usize, out: &mut Vec<Toc>) {
    let mut open: Vec<Open> = Vec::new();
    let mut overflow = 0usize;
    for (index, block) in blocks.iter().enumerate() {
        match block {
            Block::Paragraph(p) => {
                for (r, run) in p.runs.iter().enumerate() {
                    match &run.annotation {
                        Some(Annotation::FieldBegin) => {
                            if open.len() < MAX_FIELDS {
                                open.push(Open {
                                    begin: (index, r),
                                    instruction: String::new(),
                                    separate: None,
                                });
                            } else {
                                overflow += 1;
                            }
                        }
                        Some(Annotation::FieldCode(code)) => {
                            if overflow == 0
                                && let Some(top) = open.last_mut()
                                && top.separate.is_none()
                                && top.instruction.len() < 4096
                            {
                                top.instruction.push_str(code);
                            }
                        }
                        Some(Annotation::FieldSeparate) => {
                            if overflow == 0
                                && let Some(top) = open.last_mut()
                                && top.separate.is_none()
                            {
                                top.separate = Some((index, r));
                            }
                        }
                        Some(Annotation::FieldEnd) => {
                            if overflow > 0 {
                                overflow -= 1;
                            } else if let Some(field) = open.pop() {
                                push_toc(blocks, at, index, r, field, out);
                            }
                        }
                        _ => {}
                    }
                }
            }
            Block::Table(table) if depth < 8 => {
                for (r, row) in table.rows.iter().enumerate() {
                    for (c, cell) in row.cells.iter().enumerate() {
                        let mut steps = at.steps.clone();
                        steps.extend([index as u32, r as u32, c as u32]);
                        scan_blocks(&cell.blocks, &at.with_steps(steps), depth + 1, out);
                    }
                }
            }
            Block::Table(_) => {}
        }
    }
}

fn push_toc(
    _blocks: &[Block],
    at: &Path,
    end_block: usize,
    end_run: usize,
    field: Open,
    out: &mut Vec<Toc>,
) {
    let Some(switches) = Switches::parse(&field.instruction) else {
        return;
    };
    let block_path = |index: usize| {
        let mut steps = at.steps.clone();
        steps.push(index as u32);
        at.with_steps(steps)
    };
    out.push(Toc {
        story: at.story,
        first: block_path(field.begin.0),
        last: block_path(end_block),
        instruction: field.instruction.trim().to_owned(),
        levels: switches.levels,
        hyperlinks: switches.hyperlinks,
        begin_run: field.begin.1,
        separate: field.separate.map(|(block, run)| (block_path(block), run)),
        end_run,
    });
}

impl Document {
    /// The tables of contents of the body and of its table cells, in
    /// reading order of their ends (one inside another comes first).
    pub fn tocs(&self) -> Vec<Toc> {
        let mut out = Vec::new();
        scan_blocks(
            &self.body.blocks,
            &Path {
                story: StoryId::Body,
                steps: Vec::new(),
            },
            0,
            &mut out,
        );
        out
    }

    /// The table of contents the paragraph at `path` is part of, the
    /// innermost.
    pub fn toc_at(&self, path: &Path) -> Option<Toc> {
        self.tocs()
            .into_iter()
            .filter(|toc| toc.contains(path))
            .min_by_key(|toc| {
                toc.last
                    .steps
                    .last()
                    .copied()
                    .unwrap_or(0)
                    .saturating_sub(toc.first.steps.last().copied().unwrap_or(0))
            })
    }
}

// ---------------------------------------------------------------------------
// Entries
// ---------------------------------------------------------------------------

/// One line of a table of contents.
#[derive(Clone, Debug, PartialEq)]
pub struct TocEntry {
    /// 1 for the top outline level.
    pub level: u8,
    /// The heading's number as the document shows it (`1.`, `第一章`).
    pub label: Option<String>,
    /// The heading's visible text.
    pub text: String,
    /// The page as the page shows its number; to be set by the caller
    /// (layout knows it). Empty counts as `1`.
    pub page: String,
    /// The heading's paragraph.
    pub target: Path,
}

/// The visible text of a heading: text and the readings of ruby text, a
/// line break or tab as a space; no notes, drawings, page breaks, hidden or
/// deleted text. White space at the ends goes.
fn visible_text(p: &Paragraph) -> String {
    let mut text = String::new();
    for run in &p.runs {
        if run.look.hidden {
            continue;
        }
        match &run.kind {
            Inline::Text | Inline::Ruby(_) => text.push_str(&run.text),
            Inline::Tab | Inline::Break(crate::Break::Line) => text.push(' '),
            _ => {}
        }
    }
    text.trim().to_owned()
}

/// The entries for the headings of the body within `levels` (1 for the top
/// outline level), in reading order, with no page set. Paragraphs in tables
/// of contents are not headings.
pub fn toc_entries(doc: &Document, levels: RangeInclusive<u8>) -> Vec<TocEntry> {
    let tocs = doc.tocs();
    let mut out = Vec::new();
    for (path, p) in doc.paragraphs_in(StoryId::Body) {
        let Some(level) = p.props.outline_level else {
            continue;
        };
        let level = level.saturating_add(1);
        if !levels.contains(&level) || tocs.iter().any(|toc| toc.contains(&path)) {
            continue;
        }
        let text = visible_text(p);
        if text.is_empty() {
            continue;
        }
        let label = p
            .label
            .as_ref()
            .map(|label| label.text.trim())
            .filter(|label| label.chars().any(char::is_alphanumeric))
            .map(str::to_owned);
        out.push(TocEntry {
            level,
            label,
            text,
            page: String::new(),
            target: path,
        });
    }
    out
}

// ---------------------------------------------------------------------------
// Bookmarks of headings
// ---------------------------------------------------------------------------

/// The `_Toc…` bookmark whose start is in the paragraph at `path`.
fn heading_bookmark(doc: &Document, path: &Path) -> Option<String> {
    let p = doc.paragraph(path)?;
    p.runs.iter().find_map(|run| match &run.annotation {
        Some(Annotation::BookmarkStart { name, .. }) if is_toc_name(name) => Some(name.to_string()),
        _ => None,
    })
}

fn is_toc_name(name: &str) -> bool {
    name.len() >= 4 && name.is_char_boundary(4) && name[..4].eq_ignore_ascii_case("_Toc")
}

/// The next number for a `_Toc` bookmark: above any the document has.
fn next_toc_number(doc: &Document) -> u64 {
    doc.bookmarks()
        .iter()
        .filter(|bookmark| is_toc_name(&bookmark.name))
        .filter_map(|bookmark| bookmark.name[4..].parse::<u64>().ok())
        .max()
        .map_or(100_000_001, |max| max.saturating_add(1).max(100_000_001))
}

/// Make sure each entry's heading has a `_Toc…` bookmark around its text;
/// the names, in the entries' order.
fn ensure_bookmarks(doc: &mut Document, entries: &[TocEntry]) -> Vec<Option<String>> {
    let mut next = next_toc_number(doc);
    let mut id = max_bookmark_id(doc).saturating_add(1);
    let mut names = Vec::with_capacity(entries.len());
    for entry in entries {
        if let Some(name) = heading_bookmark(doc, &entry.target) {
            names.push(Some(name));
            continue;
        }
        let Some(len) = doc.paragraph(&entry.target).map(Paragraph::len) else {
            names.push(None);
            continue;
        };
        let name = format!("_Toc{next}");
        let from = Pos::new(entry.target.clone(), 0);
        let to = Pos::new(entry.target.clone(), len);
        if put_markers(doc, &name, id, &from, &to).is_ok() {
            next = next.saturating_add(1);
            id = id.saturating_add(1);
            names.push(Some(name));
        } else {
            names.push(None);
        }
    }
    names
}

// ---------------------------------------------------------------------------
// Making the paragraphs
// ---------------------------------------------------------------------------

/// The paragraph style of a level, if the document has it.
fn toc_style(styles: &StyleSheet, level: u8) -> Option<&crate::Style> {
    let id = format!("toc{level}");
    let name = format!("toc {level}");
    styles.styles.iter().find(|style| {
        style.kind == StyleKind::Paragraph
            && (style.id.eq_ignore_ascii_case(&id) || style.name.eq_ignore_ascii_case(&name))
    })
}

/// The level a paragraph of a table of contents is of, by its style.
fn style_level(styles: &StyleSheet, p: &Paragraph) -> Option<u8> {
    let id = p.props.style.as_deref()?;
    let style = styles.get(id)?;
    (1..=MAX_LEVEL).find(|level| {
        style.id.eq_ignore_ascii_case(&format!("toc{level}"))
            || style.name.eq_ignore_ascii_case(&format!("toc {level}"))
    })
}

fn marker(look: &RunLook, annotation: Annotation) -> Run {
    let mut run = Run::object(Inline::Marker, look.clone());
    run.annotation = Some(annotation);
    run
}

/// What is needed to make the paragraphs of the entries.
struct Maker {
    styles: Arc<StyleSheet>,
    layer: Option<Arc<crate::CellLayer>>,
    /// The width the lines have room for.
    width: Twips,
    switches: Switches,
    /// The properties and base look of an old entry of each level.
    samples: HashMap<u8, (ParaProps, RunLook)>,
}

impl Maker {
    fn new(doc: &Document, place: &Path, switches: Switches) -> Maker {
        Maker {
            styles: doc.styles.clone(),
            layer: cell_layer_of(doc, place),
            width: super::space_for_block(doc, place),
            switches,
            samples: HashMap::new(),
        }
    }

    /// The properties and base look of a paragraph of the table.
    fn props_for(&self, level: u8, labelled: bool) -> (ParaProps, RunLook) {
        if let Some((props, base)) = self.samples.get(&level) {
            return (props.clone(), base.clone());
        }
        let style = toc_style(&self.styles, level);
        let (mut props, base) =
            style_base(&self.styles, self.layer.as_deref(), style.map(|s| &*s.id));
        props.style = style.map(|s| s.id.clone());
        props.outline_level = None;
        props.list = None;
        if style.is_none() {
            props.indent_left = 220 * (Twips::from(level) - 1);
            props.first_line = 0;
        }
        let right = (self.width - props.indent_right).max(1);
        props.tabs.retain(|tab| tab.position != right);
        if labelled {
            let left = 440 * Twips::from(level);
            if left < right && !props.tabs.iter().any(|tab| tab.position == left) {
                props.tabs.push(TabStop {
                    position: left,
                    align: TabAlign::Left,
                    leader: TabLeader::None,
                });
            }
        }
        props.tabs.push(TabStop {
            position: right,
            align: TabAlign::Right,
            leader: TabLeader::Dots,
        });
        props.tabs.sort_by_key(|tab| tab.position);
        (props, base)
    }

    /// The paragraph of one entry; `head` are the runs that start the field
    /// when it is the first. `bookmark` is the name of the heading's
    /// bookmark.
    fn entry(&self, entry: &TocEntry, bookmark: Option<&str>, head: Vec<Run>) -> Paragraph {
        let (props, base) = self.props_for(entry.level, entry.label.is_some());
        let link = bookmark.filter(|_| self.switches.hyperlinks).map(|name| {
            Arc::new(Link {
                target: format!("#{name}"),
                tooltip: None,
            })
        });
        let look = &base;
        let mut runs = head;
        let first = runs.len();
        if let Some(label) = &entry.label {
            runs.push(Run::text(label.clone(), look.clone()));
            runs.push(Run::object(Inline::Tab, look.clone()));
        }
        runs.push(Run::text(entry.text.clone(), look.clone()));
        let pages = !self
            .switches
            .no_pages
            .as_ref()
            .is_some_and(|skip| skip.contains(&entry.level));
        if pages {
            let page = if entry.page.trim().is_empty() {
                "1"
            } else {
                entry.page.trim()
            };
            runs.push(Run::object(Inline::Tab, look.clone()));
            match (&link, bookmark) {
                (Some(_), Some(name)) => {
                    runs.push(marker(look, Annotation::FieldBegin));
                    runs.push(marker(
                        look,
                        Annotation::FieldCode(format!(" PAGEREF {name} \\h ").into()),
                    ));
                    runs.push(marker(look, Annotation::FieldSeparate));
                    runs.push(Run::text(page, look.clone()));
                    runs.push(marker(look, Annotation::FieldEnd));
                }
                _ => runs.push(Run::text(page, look.clone())),
            }
        }
        for run in &mut runs[first..] {
            run.link = link.clone();
        }
        Paragraph {
            runs,
            props,
            mark: base.clone(),
            base,
            label: None,
            section: None,
            source: None,
            changes: Default::default(),
            lead: Vec::new(),
        }
    }

    /// The paragraphs of all entries; the first starts with `head`.
    fn entries(
        &self,
        entries: &[TocEntry],
        names: &[Option<String>],
        head: Vec<Run>,
    ) -> Vec<Paragraph> {
        let mut head = Some(head);
        entries
            .iter()
            .zip(names)
            .map(|(entry, name)| {
                self.entry(entry, name.as_deref(), head.take().unwrap_or_default())
            })
            .collect()
    }

    /// The paragraph that ends the field, with the runs it has to have.
    fn end_paragraph(&self, runs: Vec<Run>) -> Paragraph {
        let (mut props, base) = style_base(&self.styles, self.layer.as_deref(), None);
        props.style = None;
        Paragraph {
            runs,
            props,
            mark: base.clone(),
            base,
            label: None,
            section: None,
            source: None,
            changes: Default::default(),
            lead: Vec::new(),
        }
    }
}

// ---------------------------------------------------------------------------
// Inserting
// ---------------------------------------------------------------------------

/// Insert a table of contents at `at` for the headings `entries` (made by
/// [`toc_entries`] for the same `levels`, with their pages set). In the
/// body or one of its table cells. It goes before the paragraph `at` is in
/// when `at` is at its start, after it at its end and in the middle it
/// splits the paragraph; an empty paragraph becomes the one that ends the
/// field. Each heading gets a hidden bookmark `_Toc…` around its text (see
/// the module documentation). Returns the table made.
pub fn insert_toc(
    doc: &mut Document,
    at: &Pos,
    levels: RangeInclusive<u8>,
    entries: &[TocEntry],
) -> Result<Toc, TocError> {
    if !at.path.story.is_body() {
        return Err(TocError::NotInBody);
    }
    let Some(p) = doc.paragraph(&at.path) else {
        return Err(TocError::NotInBody);
    };
    if doc.tocs().iter().any(|toc| toc.contains(&at.path)) {
        return Err(TocError::InsideToc);
    }
    if entries.is_empty() {
        return Err(TocError::NoHeadings);
    }
    let (from, to) = (*levels.start(), *levels.end());
    let levels = from.clamp(1, MAX_LEVEL)..=to.clamp(from.clamp(1, MAX_LEVEL), MAX_LEVEL);
    let instruction = instruction_for(&levels);
    let switches = Switches::parse(&instruction).expect("a TOC code");
    let (empty, len) = (p.is_empty(), p.len());
    let offset = at.offset.min(len);
    let names = ensure_bookmarks(doc, entries);
    // Where the paragraphs go: an index in the blocks `at` is among.
    let step = at.path.steps.last().copied().unwrap_or(0) as usize;
    let (place, index) = if empty || offset == 0 {
        (at.path.clone(), step)
    } else if offset >= len {
        (at.path.clone(), step + 1)
    } else {
        let second = split_raw(doc, at, false);
        let step = second.path.steps.last().copied().unwrap_or(0) as usize;
        (second.path, step)
    };
    let maker = Maker::new(doc, &place, switches);
    let look = doc.styles.paragraph_look(None).1.clone();
    let head = vec![
        marker(&look, Annotation::FieldBegin),
        marker(&look, Annotation::FieldCode(instruction.into())),
        marker(&look, Annotation::FieldSeparate),
    ];
    let mut blocks: Vec<Block> = maker
        .entries(entries, &names, head)
        .into_iter()
        .map(Block::paragraph)
        .collect();
    let first = place.with_steps({
        let mut steps = place.steps.clone();
        *steps.last_mut().expect("a path has steps") = index as u32;
        steps
    });
    let count = blocks.len();
    let reuse = empty && offset == 0;
    if !reuse {
        let end = maker.end_paragraph(vec![marker(&look, Annotation::FieldEnd)]);
        blocks.push(Block::paragraph(end));
    }
    let Some(siblings) = doc.siblings_mut(&place) else {
        return Err(TocError::NotInBody);
    };
    let index = index.min(siblings.len());
    siblings.splice(index..index, blocks);
    if reuse && let Some(Block::Paragraph(end)) = siblings.get_mut(index + count) {
        let end = Arc::make_mut(end);
        let look = end.base.clone();
        end.runs.insert(0, marker(&look, Annotation::FieldEnd));
    }
    doc.renumber();
    doc.tocs()
        .into_iter()
        .find(|toc| toc.first == first)
        .ok_or(TocError::NoToc)
}

// ---------------------------------------------------------------------------
// Updating
// ---------------------------------------------------------------------------

/// Whether a run has something to show or to keep in a paragraph's text.
fn has_content(run: &Run) -> bool {
    !run.text.is_empty()
}

/// Rebuild the table of contents `toc` for the headings `entries` (made by
/// [`toc_entries`] for `toc.levels`, with their pages set). The code and the
/// markers that start and end the field stay as they are; the entries are
/// made anew in the styles the old ones had. Returns the table as it is
/// now. With no entries, or a table that cannot be rebuilt (see
/// [`TocError`]), nothing changes.
pub fn update_toc(doc: &mut Document, toc: &Toc, entries: &[TocEntry]) -> Result<Toc, TocError> {
    toc.check()?;
    let switches = Switches::parse(&toc.instruction).ok_or(TocError::NoToc)?;
    if entries.is_empty() {
        return Err(TocError::NoHeadings);
    }
    let n = toc.first.steps.len();
    let (i0, i1) = (
        toc.first.steps[n - 1] as usize,
        toc.last.steps[n - 1] as usize,
    );
    let siblings = doc.siblings(&toc.first).ok_or(TocError::NoToc)?;
    if i0 > i1 || i1 >= siblings.len() {
        return Err(TocError::NoToc);
    }
    let paragraph_at = |i: usize| {
        siblings[i]
            .as_paragraph()
            .ok_or(TocError::NotSupportedLayout)
    };
    let first = paragraph_at(i0)?;
    let last = paragraph_at(i1)?;
    // The markers have to be where the table says.
    let marked = |p: &Paragraph, run: usize, what: &Annotation| {
        p.runs.get(run).and_then(|r| r.annotation.as_ref()) == Some(what)
    };
    let (sep_path, sep_run) = toc.separate.clone().ok_or(TocError::NotSupportedLayout)?;
    if sep_path != toc.first
        || !marked(first, toc.begin_run, &Annotation::FieldBegin)
        || !marked(first, sep_run, &Annotation::FieldSeparate)
        || !marked(last, toc.end_run, &Annotation::FieldEnd)
        || sep_run < toc.begin_run
    {
        return Err(TocError::NotSupportedLayout);
    }
    // Nothing but the field in its paragraphs, and no section ends in it.
    let head: Vec<Run> = first.runs[..=sep_run].to_vec();
    if head.iter().any(has_content) {
        return Err(TocError::NotSupportedLayout);
    }
    let tail: Vec<Run> = last.runs[toc.end_run..].to_vec();
    if tail.iter().any(has_content) {
        return Err(TocError::NotSupportedLayout);
    }
    if (i0..i1).any(|i| {
        siblings[i]
            .as_paragraph()
            .is_some_and(|p| p.section.is_some())
    }) {
        return Err(TocError::NotSupportedLayout);
    }
    if i0 == i1 && sep_run >= toc.end_run {
        return Err(TocError::NotSupportedLayout);
    }

    // The look the old entries had, by level.
    let mut maker = Maker::new(doc, &toc.first, switches);
    for block in &siblings[i0..=i1] {
        if let Block::Paragraph(p) = block
            && let Some(level) = style_level(&doc.styles, p)
        {
            maker
                .samples
                .entry(level)
                .or_insert_with(|| (p.props.clone(), p.base.clone()));
        }
    }
    let end_paragraph = if i0 == i1 {
        maker.end_paragraph(tail)
    } else {
        let mut end = last.clone();
        end.runs = tail;
        end
    };
    let old_first = i0;
    let toc_first = toc.first.clone();

    let names = if maker.switches.hyperlinks {
        ensure_bookmarks(doc, entries)
    } else {
        vec![None; entries.len()]
    };
    let mut blocks: Vec<Block> = maker
        .entries(entries, &names, head)
        .into_iter()
        .map(Block::paragraph)
        .collect();
    blocks.push(Block::paragraph(end_paragraph));
    let siblings = doc.siblings_mut(&toc_first).ok_or(TocError::NoToc)?;
    siblings.splice(old_first..=i1, blocks);
    doc.renumber();
    doc.tocs()
        .into_iter()
        .find(|t| t.first == toc_first)
        .ok_or(TocError::NoToc)
}
