//! Find and replace across the slides.
//!
//! The search runs over the texts of every slide, in slide order and, inside
//! a slide, in drawing order, the notes last: the slide's own shapes with
//! text (title and body placeholders, text boxes, autoshapes), and its
//! notes. Text a slide only inherits from its layout or master is not
//! searched. The texts of a slide come from [`slide_texts`], which gives
//! each with an [`TextAddress`]; a new kind of text is added there and in
//! [`replace_at`], nowhere else. A table is one shape: its cells come in
//! reading order (row by row, a merged cell once, at its first place) where
//! the table stands in the drawing order.
//!
//! A match lies inside one paragraph (one line of the notes). A match in a
//! shape is selected in it; the notes are edited in the shell's panel, so a
//! match there is only reported, with its byte range in the notes text.

use std::ops::Range;

use aster_slides::edit::TextPos;
use aster_slides::{Shape, Slide, TextBody};

use super::body;
use super::{Selection, SlideView};

/// How a search compares text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FindOptions {
    /// Capitals and small letters differ.
    pub case_sensitive: bool,
    /// The match is not part of a longer word. Han, kana and Hangul have no
    /// words here: a match among them is always whole.
    pub whole_word: bool,
}

/// Which text of a slide.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextAddress {
    /// The text of the shape at this index of the slide's shapes.
    Shape(usize),
    /// The text of a cell of the table at this index of the slide's shapes.
    Cell {
        shape: usize,
        row: usize,
        column: usize,
    },
    /// The speaker notes.
    Notes,
}

/// A text of a slide.
pub enum SlideText<'a> {
    /// Paragraphs with looks.
    Body(&'a TextBody),
    /// Plain text, one paragraph per line (the notes).
    Notes(&'a str),
}

/// The texts of a slide with their addresses, in the order they are
/// searched: the shapes' in drawing order, then the notes.
pub fn slide_texts(slide: &Slide) -> impl Iterator<Item = (TextAddress, SlideText<'_>)> {
    let shapes = slide
        .shapes
        .iter()
        .enumerate()
        .filter(|(_, shape)| !shape.inherited)
        .flat_map(|(i, shape)| {
            let own = shape
                .text
                .as_ref()
                .map(|body| (TextAddress::Shape(i), SlideText::Body(body)));
            let cells = shape.table.iter().flat_map(move |table| {
                table.rows.iter().enumerate().flat_map(move |(row, r)| {
                    r.cells
                        .iter()
                        .enumerate()
                        .filter_map(move |(column, cell)| {
                            let body = cell.text.as_ref().filter(|_| !cell.merged)?;
                            let address = TextAddress::Cell {
                                shape: i,
                                row,
                                column,
                            };
                            Some((address, SlideText::Body(body)))
                        })
                })
            });
            own.into_iter().chain(cells)
        });
    let notes = slide
        .notes
        .as_deref()
        .map(|notes| (TextAddress::Notes, SlideText::Notes(notes)));
    shapes.chain(notes)
}

/// Where a match is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MatchPlace {
    /// In a shape's text, or in the text of a cell of a table (`cell`: row
    /// and column), from `start` to `end`: selected there.
    Shape {
        shape: usize,
        cell: Option<(usize, usize)>,
        start: TextPos,
        end: TextPos,
    },
    /// In the notes of the slide: a byte range of the notes text.
    Notes { start: usize, end: usize },
}

/// A match, in the slide it is on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub slide: usize,
    pub place: MatchPlace,
}

/// What `find` remembers for `replace`.
#[derive(Clone, Debug, Default)]
pub(crate) struct SearchState {
    query: String,
    options: FindOptions,
    last: Option<Match>,
    /// Every match of one search at one revision, for
    /// [`SlideView::match_position`].
    positions: std::cell::RefCell<Option<Positions>>,
}

impl SearchState {
    /// Forget the matches counted for the position (the presentation was
    /// replaced).
    pub(crate) fn forget_positions(&self) {
        *self.positions.borrow_mut() = None;
    }
}

/// The matches of a search, in order, at the revision they were found.
#[derive(Clone, Debug)]
struct Positions {
    version: u64,
    query: String,
    options: FindOptions,
    all: Vec<Match>,
}

/// A match with the order it comes in.
struct Hit {
    slide: usize,
    address: TextAddress,
    /// The paragraph (for notes, the line) and the byte range in it.
    para: usize,
    range: Range<usize>,
    /// For the notes: the byte offset of the line in the notes text.
    line_start: usize,
}

impl Hit {
    /// Where it starts, for ordering: slide, text (notes last), paragraph,
    /// offset.
    fn key(&self) -> Key {
        let (shape, cell) = rank(self.address);
        (self.slide, shape, cell, self.para, self.range.start)
    }

    fn found(&self) -> Match {
        let place = match self.address {
            TextAddress::Shape(shape) => MatchPlace::Shape {
                shape,
                cell: None,
                start: TextPos::new(self.para, self.range.start),
                end: TextPos::new(self.para, self.range.end),
            },
            TextAddress::Cell { shape, row, column } => MatchPlace::Shape {
                shape,
                cell: Some((row, column)),
                start: TextPos::new(self.para, self.range.start),
                end: TextPos::new(self.para, self.range.end),
            },
            TextAddress::Notes => MatchPlace::Notes {
                start: self.line_start + self.range.start,
                end: self.line_start + self.range.end,
            },
        };
        Match {
            slide: self.slide,
            place,
        }
    }
}

/// The order of searching: slide, shape, cell, paragraph, offset.
type Key = (usize, usize, usize, usize, usize);

/// Where a text comes in the order: its shape, and its cell in it (0 for
/// the shape's own text, then row by row).
fn rank(address: TextAddress) -> (usize, usize) {
    match address {
        TextAddress::Shape(i) => (i, 0),
        TextAddress::Cell { shape, row, column } => (shape, row * 1000 + column + 1),
        TextAddress::Notes => (usize::MAX, 0),
    }
}

fn fold(c: char, options: FindOptions) -> char {
    if options.case_sensitive {
        c
    } else {
        c.to_lowercase().next().unwrap_or(c)
    }
}

fn is_word(c: char) -> bool {
    (c.is_alphanumeric() || c == '_')
        && !matches!(c,
            '\u{3040}'..='\u{30FF}'
            | '\u{31F0}'..='\u{31FF}'
            | '\u{FF66}'..='\u{FF9F}'
            | '\u{AC00}'..='\u{D7AF}'
            | '\u{1100}'..='\u{11FF}'
            | '\u{3400}'..='\u{9FFF}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{20000}'..='\u{3FFFF}')
}

/// The byte ranges of the matches of `query` in `text`, left to right, not
/// overlapping.
pub(crate) fn matches_in(text: &str, query: &str, options: FindOptions) -> Vec<Range<usize>> {
    let wanted: Vec<char> = query.chars().map(|c| fold(c, options)).collect();
    if wanted.is_empty() {
        return Vec::new();
    }
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i + wanted.len() <= chars.len() {
        let same = wanted
            .iter()
            .enumerate()
            .all(|(k, w)| fold(chars[i + k].1, options) == *w);
        if same {
            let last = i + wanted.len();
            let whole = !options.whole_word || {
                let before = i
                    .checked_sub(1)
                    .is_some_and(|b| is_word(chars[b].1) && is_word(chars[i].1));
                let after = chars
                    .get(last)
                    .is_some_and(|c| is_word(c.1) && is_word(chars[last - 1].1));
                !before && !after
            };
            if whole {
                let end = chars.get(last).map_or(text.len(), |c| c.0);
                out.push(chars[i].0..end);
                i = last;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// Every match in the slides, in order.
fn hits(slides: &[Slide], query: &str, options: FindOptions) -> Vec<Hit> {
    let mut out = Vec::new();
    if query.is_empty() {
        return out;
    }
    for (slide_index, slide) in slides.iter().enumerate() {
        for (address, text) in slide_texts(slide) {
            match text {
                SlideText::Body(body) => {
                    for (para, paragraph) in body.paragraphs.iter().enumerate() {
                        for range in matches_in(&paragraph.text(), query, options) {
                            out.push(Hit {
                                slide: slide_index,
                                address,
                                para,
                                range,
                                line_start: 0,
                            });
                        }
                    }
                }
                SlideText::Notes(notes) => {
                    let mut line_start = 0;
                    for (para, line) in notes.split('\n').enumerate() {
                        for range in matches_in(line, query, options) {
                            out.push(Hit {
                                slide: slide_index,
                                address,
                                para,
                                range,
                                line_start,
                            });
                        }
                        line_start += line.len() + 1;
                    }
                }
            }
        }
    }
    out
}

/// Replace the matches `hits` of one text of a slide with `with`; returns
/// how many. `hits` are in order.
/// The text of a shape, or of a cell of its table.
fn text_of_mut(shape: &mut Shape, cell: Option<(usize, usize)>) -> Option<&mut TextBody> {
    match cell {
        None => shape.text.as_mut(),
        Some((r, c)) => shape
            .table
            .as_mut()?
            .rows
            .get_mut(r)?
            .cells
            .get_mut(c)?
            .text
            .as_mut(),
    }
}

fn replace_at(slide: &mut Slide, address: TextAddress, hits: &[&Hit], with: &str) -> usize {
    match address {
        TextAddress::Shape(_) | TextAddress::Cell { .. } => {
            let (shape, cell) = match address {
                TextAddress::Cell { shape, row, column } => (shape, Some((row, column))),
                TextAddress::Shape(shape) => (shape, None),
                TextAddress::Notes => return 0,
            };
            let Some(body) = slide
                .shapes
                .get_mut(shape)
                .and_then(|s| text_of_mut(s, cell))
            else {
                return 0;
            };
            let mut done = 0;
            // From the end, so that offsets before stay right.
            for hit in hits.iter().rev() {
                let (start, end) = (
                    TextPos::new(hit.para, hit.range.start),
                    TextPos::new(hit.para, hit.range.end),
                );
                if body.replace_text(start, end, with).is_some() {
                    done += 1;
                }
            }
            done
        }
        TextAddress::Notes => {
            let Some(notes) = slide.notes.as_mut() else {
                return 0;
            };
            for hit in hits.iter().rev() {
                let found = hit.found();
                if let MatchPlace::Notes { start, end } = found.place {
                    notes.replace_range(start..end, with);
                }
            }
            let done = hits.len();
            if notes.trim().is_empty() {
                slide.notes = None;
            }
            done
        }
    }
}

impl SlideView {
    /// Whether a search can run: there are slides and no show is on.
    pub fn can_find(&self) -> bool {
        self.count() > 0 && !self.presenting
    }

    /// Every match of `query` in all the slides, in the order they are
    /// searched.
    pub fn find_all(&self, query: &str, options: FindOptions) -> Vec<Match> {
        hits(&self.presentation.slides, query, options)
            .iter()
            .map(Hit::found)
            .collect()
    }

    /// How many matches `query` has in all the slides.
    pub fn match_count(&self, query: &str, options: FindOptions) -> usize {
        hits(&self.presentation.slides, query, options).len()
    }

    /// Go to the next (or, with `forward` false, previous) match of `query`
    /// after the selection (or the match before, when the notes had the
    /// last), wrapping around at the ends of the presentation. A match in a
    /// shape is selected in it, on its slide, which becomes the current one;
    /// a match in the notes is only returned, the slide made current, the
    /// shell selects it in the notes panel. `None` when there is no match
    /// (or the search cannot run, see [`SlideView::can_find`]). A
    /// composition in progress is committed first.
    pub fn find(&mut self, query: &str, options: FindOptions, forward: bool) -> Option<Match> {
        self.commit_preedit();
        if !self.can_find() {
            return None;
        }
        let all = hits(&self.presentation.slides, query, options);
        self.search.query = query.to_owned();
        self.search.options = options;
        if all.is_empty() {
            self.search.last = None;
            return None;
        }
        // The place the search goes on from.
        let current = self.current;
        let (from, to): (Key, Key) = match (&self.selection, &self.search.last) {
            (
                Selection::Text {
                    shape,
                    cell,
                    anchor,
                    caret,
                },
                _,
            ) => {
                let sub = cell.map_or(0, |(r, c)| r * 1000 + c + 1);
                (
                    (
                        current,
                        *shape,
                        sub,
                        anchor.min(caret).para,
                        anchor.min(caret).offset,
                    ),
                    (
                        current,
                        *shape,
                        sub,
                        anchor.max(caret).para,
                        anchor.max(caret).offset,
                    ),
                )
            }
            (Selection::Shape(shape), _) => {
                let at = (current, *shape, 0, 0, 0);
                (at, at)
            }
            // A range of cells: from its first cell to after its last.
            (
                Selection::Cells {
                    shape,
                    anchor,
                    head,
                },
                _,
            ) => {
                let first = (anchor.0.min(head.0), anchor.1.min(head.1));
                let last = (anchor.0.max(head.0), anchor.1.max(head.1));
                (
                    (current, *shape, first.0 * 1000 + first.1 + 1, 0, 0),
                    (current, *shape, last.0 * 1000 + last.1 + 2, 0, 0),
                )
            }
            // Several shapes: the search goes on from the first of them.
            (Selection::Shapes(shapes) | Selection::Objects { shapes, .. }, _) => {
                let at = (current, shapes.first().copied().unwrap_or(0), 0, 0, 0);
                (at, at)
            }
            (
                Selection::None,
                Some(Match {
                    slide,
                    place: MatchPlace::Notes { start, end },
                }),
            ) if *slide == current => {
                // The notes' lines count from their start here: any order
                // inside the notes is by byte offset.
                (
                    (current, usize::MAX, 0, 0, *start),
                    (current, usize::MAX, 0, 0, *end),
                )
            }
            (Selection::None, _) => {
                let at = (current, 0, 0, 0, 0);
                (at, at)
            }
        };
        let notes_key = |hit: &Hit| match hit.address {
            // Compare notes matches by their place in the whole text.
            TextAddress::Notes => (
                hit.slide,
                usize::MAX,
                0,
                0,
                hit.line_start + hit.range.start,
            ),
            _ => hit.key(),
        };
        let chosen = if forward {
            all.iter()
                .find(|hit| notes_key(hit) >= to)
                .unwrap_or(&all[0])
        } else {
            all.iter()
                .rev()
                .find(|hit| notes_key(hit) < from)
                .unwrap_or(&all[all.len() - 1])
        };
        let found = chosen.found();
        if found.slide != self.current {
            self.go_to(found.slide);
        }
        if let MatchPlace::Shape {
            shape,
            cell,
            start,
            end,
        } = &found.place
        {
            self.selection = Selection::Text {
                shape: *shape,
                cell: *cell,
                anchor: *start,
                caret: *end,
            };
            self.goal_x = None;
            self.touch();
        } else {
            self.leave_text();
            self.selection = Selection::None;
            self.touch();
        }
        self.search.last = Some(found.clone());
        Some(found)
    }

    /// Whether [`SlideView::replace`] has a match to replace: the last one
    /// `find` went to, still selected in its shape (or still in the notes of
    /// the current slide).
    pub fn can_replace(&self) -> bool {
        !self.presenting && self.valid_match().is_some()
    }

    /// The match `find` went to, if it is still there.
    fn valid_match(&self) -> Option<Match> {
        let found = self.search.last.clone()?;
        let slide = self.presentation.slides.get(found.slide)?;
        if found.slide != self.current {
            return None;
        }
        let (query, options) = (&self.search.query, self.search.options);
        match &found.place {
            MatchPlace::Shape {
                shape,
                cell,
                start,
                end,
            } => {
                let Selection::Text {
                    shape: selected,
                    cell: selected_cell,
                    anchor,
                    caret,
                } = &self.selection
                else {
                    return None;
                };
                if selected != shape
                    || selected_cell != cell
                    || anchor.min(caret) != start
                    || anchor.max(caret) != end
                {
                    return None;
                }
                let body = super::tables::text_of(slide.shapes.get(*shape)?, *cell)?;
                let text = body.paragraphs.get(start.para)?.text();
                matches_in(&text, query, options)
                    .contains(&(start.offset..end.offset))
                    .then_some(found)
            }
            MatchPlace::Notes { start, end } => {
                let notes = slide.notes.as_deref()?;
                let line_start = notes[..(*start).min(notes.len())]
                    .rfind('\n')
                    .map_or(0, |i| i + 1);
                let line_end = notes[line_start..]
                    .find('\n')
                    .map_or(notes.len(), |i| line_start + i);
                matches_in(&notes[line_start..line_end], query, options)
                    .contains(&(start - line_start..end - line_start))
                    .then_some(found)
            }
        }
    }

    /// Replace the match `find` went to with `with`, keeping the look of its
    /// first character; the caret goes after the new text (the shell then
    /// calls `find` for the next match). One step of undo. Returns whether
    /// there was a match to replace.
    pub fn replace(&mut self, with: &str) -> bool {
        self.commit_preedit();
        let Some(found) = self.valid_match().filter(|_| !self.presenting) else {
            return false;
        };
        let done = match found.place {
            MatchPlace::Shape {
                shape,
                cell,
                start,
                end,
            } => self.edit(None, |slide, selection, _| {
                let Some(body) = slide
                    .shapes
                    .get_mut(shape)
                    .and_then(|s| text_of_mut(s, cell))
                else {
                    return false;
                };
                let Some(caret) = body.replace_text(start, end, with) else {
                    return false;
                };
                *selection = Selection::Text {
                    shape,
                    cell,
                    anchor: caret,
                    caret,
                };
                true
            }),
            MatchPlace::Notes { start, end } => self.edit(None, |slide, _, _| {
                let Some(notes) = slide.notes.as_mut() else {
                    return false;
                };
                notes.replace_range(start..end, with);
                if notes.trim().is_empty() {
                    slide.notes = None;
                }
                true
            }),
        };
        if done {
            self.search.last = None;
        }
        done
    }

    /// Replace every match of `query` in the presentation with `with`, in
    /// one step of undo; returns how many were replaced. The selection is
    /// cleared. Bodies that shrink their text on overflow or fit their
    /// shape to it are fitted again.
    pub fn replace_all(&mut self, query: &str, with: &str, options: FindOptions) -> usize {
        self.commit_preedit();
        if !self.can_find() {
            return 0;
        }
        let all = hits(&self.presentation.slides, query, options);
        if all.is_empty() {
            return 0;
        }
        let mut slides = self.presentation.slides.clone();
        let mut count = 0;
        let mut at = 0;
        while at < all.len() {
            // The run of hits in one text.
            let (slide, address) = (all[at].slide, all[at].address);
            let end = at
                + all[at..]
                    .iter()
                    .take_while(|h| h.slide == slide && h.address == address)
                    .count();
            let group: Vec<&Hit> = all[at..end].iter().collect();
            count += replace_at(&mut slides[slide], address, &group, with);
            match address {
                TextAddress::Shape(i) => {
                    let shape = &mut slides[slide].shapes[i];
                    body::shrink_to_fit(&mut self.shaper, shape);
                    body::grow_to_fit(&mut self.shaper, shape);
                }
                TextAddress::Cell { shape, .. } => {
                    // The rows are as high as the new text asks.
                    let shape = &mut slides[slide].shapes[shape];
                    super::tables::grow_to_rows(&mut self.shaper, shape);
                }
                TextAddress::Notes => {}
            }
            at = end;
        }
        if count == 0 {
            return 0;
        }
        self.search.last = None;
        self.edit_deck(|list, _| {
            *list = slides;
            true
        });
        count
    }
}

impl SlideView {
    /// Where the selection stands among the matches of `query`: the number
    /// of the match it is (counting from 1, in the order of the search:
    /// slides in order, shapes in drawing order, table cells row by row,
    /// then the notes) and how many matches there are in all. `None` when
    /// the query is empty, there is no match, or the selection is not at one
    /// (a text selected exactly as a match, or the match in the notes the
    /// last [`SlideView::find`] went to). The matches are counted once per
    /// revision of the presentation and per query, so this is cheap enough
    /// to ask after every step.
    pub fn match_position(&self, query: &str, options: FindOptions) -> Option<(usize, usize)> {
        if query.is_empty() || self.count() == 0 {
            return None;
        }
        let mut cache = self.search.positions.borrow_mut();
        let stale = cache.as_ref().is_none_or(|c| {
            c.version != self.history.version || c.query != query || c.options != options
        });
        if stale {
            let all = hits(&self.presentation.slides, query, options)
                .iter()
                .map(Hit::found)
                .collect();
            *cache = Some(Positions {
                version: self.history.version,
                query: query.to_owned(),
                options,
                all,
            });
        }
        let all = &cache.as_ref()?.all;
        let place = match &self.selection {
            Selection::Text {
                shape,
                cell,
                anchor,
                caret,
            } => MatchPlace::Shape {
                shape: *shape,
                cell: *cell,
                start: *anchor.min(caret),
                end: *anchor.max(caret),
            },
            Selection::None => match &self.search.last {
                Some(Match {
                    slide,
                    place: place @ MatchPlace::Notes { .. },
                }) if *slide == self.current => place.clone(),
                _ => return None,
            },
            _ => return None,
        };
        let index = all
            .iter()
            .position(|m| m.slide == self.current && m.place == place)?;
        Some((index + 1, all.len()))
    }
}
