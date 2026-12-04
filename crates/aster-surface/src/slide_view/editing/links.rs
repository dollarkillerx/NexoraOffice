//! Links on the slide: finding them under the pointer, following them,
//! making, changing and taking them off, and the address typed as text that
//! becomes one.
//!
//! The view never opens anything itself. [`SlideView::link_at`] says what is
//! under a point, [`SlideView::follow_link`] carries out what the view can
//! (going to a slide, stepping through the show) and hands an address that
//! may be opened back to the window ([`LinkFollow::Open`]): only `http`,
//! `https` and `mailto` addresses are ever returned that way, anything else
//! a link holds is [`LinkTarget::Other`] and is only shown.
//!
//! In the editor a plain click edits as it always did; the window follows a
//! link on Cmd+click (Ctrl elsewhere) by asking [`SlideView::follow_link_at`]
//! first. In the show a click on a link follows it the same way, and the
//! show's own click handling asks the same function before it steps on.
//!
//! What can be linked: a run of text (a selection, a caret inside a link
//! takes the whole link, a caret in a word the word) and, with a shape or
//! several selected, the shapes themselves. Setting a link is one step of
//! undo; so is the link a typed address becomes when a space or Return
//! follows it, separate from the typing so that one undo takes the link away
//! and leaves the text.

use aster_slides::edit::TextPos;
use aster_slides::link::address_before;
use aster_slides::{Link, LinkKind, Shape, TextBody};
use vello_cpu::kurbo::Point;

use super::{Selection, tables};
use crate::slide_view::SlideView;

/// What a link comes to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkTarget {
    /// A web or e-mail address that may be opened (`http`, `https`,
    /// `mailto`).
    Address(String),
    /// Slide `n` of the presentation, counting from 0.
    Slide(usize),
    /// A slide that is no longer there.
    MissingSlide,
    Next,
    Previous,
    First,
    Last,
    EndShow,
    /// Something this program does not follow (a file, another scheme, an
    /// action it does not know), as written, for a hint.
    Other(String),
}

/// A link under the pointer: where it goes and the words it carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkHint {
    pub target: LinkTarget,
    pub tooltip: Option<String>,
}

/// What following a link did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkFollow {
    /// The view went there (another slide, a step of the show).
    Done,
    /// The window opens this address (it passed the allow-list).
    Open(String),
    /// The show is over: the link was "end show", or "next" on the last
    /// slide.
    Ended,
    /// A link the program does not follow: the text for a hint.
    NotFollowed(String),
    /// The slide it points at is gone.
    Missing,
}

/// What links the selected text or shapes have.
#[derive(Clone, Debug, PartialEq)]
pub enum LinkState {
    /// Nothing is selected that can take a link.
    Unavailable,
    /// It can, and has none.
    None,
    /// One link, and the text it covers (empty for shapes).
    One { link: Link, text: String },
    /// Several different ones.
    Mixed,
}

/// The pointer hits a shape's body: its outline for a line, its frame
/// for anything else.
fn hits(view: &SlideView, shape: &Shape, point: Point) -> bool {
    let (rect, transform) = view.placed(shape);
    let local = transform.inverse() * point;
    if shape.geometry == aster_slides::Geometry::Line {
        let (a, b) = (Point::new(rect.x0, rect.y0), Point::new(rect.x1, rect.y1));
        super::distance_to_segment(local, a, b) <= 5.0 * view.s()
    } else if let Some(near) = super::connector_hit::distance(shape, rect, local) {
        near <= 5.0 * view.s()
    } else {
        rect.contains(local)
    }
}

/// Whether anything of a body carries a link.
fn has_links(body: &TextBody) -> bool {
    body.paragraphs
        .iter()
        .any(|p| p.runs.iter().any(|r| r.link.is_some()))
}

/// The shape, its table cell and the two ends of the text a link edit works on.
type LinkScope = (usize, Option<(usize, usize)>, TextPos, TextPos);

impl SlideView {
    /// The target of a link kind in this presentation.
    fn target_of(&self, kind: &LinkKind) -> LinkTarget {
        match kind {
            LinkKind::Address(_) => match kind.openable() {
                Some(url) => LinkTarget::Address(url.to_owned()),
                None => match kind {
                    LinkKind::Address(text) => LinkTarget::Other(text.clone()),
                    _ => unreachable!("an address"),
                },
            },
            LinkKind::Slide(id) => match self.presentation.slide_index(*id) {
                Some(index) => LinkTarget::Slide(index),
                None => LinkTarget::MissingSlide,
            },
            LinkKind::Next => LinkTarget::Next,
            LinkKind::Previous => LinkTarget::Previous,
            LinkKind::First => LinkTarget::First,
            LinkKind::Last => LinkTarget::Last,
            LinkKind::EndShow => LinkTarget::EndShow,
            LinkKind::Other(text) => LinkTarget::Other(text.clone()),
        }
    }

    /// The link of the linked text under a point, if the point is on the
    /// text of a run that has one.
    fn text_link_at(
        &mut self,
        shape: usize,
        cell: Option<(usize, usize)>,
        point: Point,
    ) -> Option<Link> {
        let presentation = self.presentation.clone();
        let found = presentation.slides.get(self.current)?.shapes.get(shape)?;
        let body = tables::text_of(found, cell)?;
        if !has_links(body) {
            return None;
        }
        let laid = self.text_layout(shape, cell)?;
        let (rect, _) = self.placed(found);
        // The text turns with the shape but is not mirrored.
        let transform = super::shapes::text_transform(found, rect);
        let rect = match cell {
            Some(at) => tables::inside(rect, self.cell_rect(shape, at)?),
            None => rect,
        };
        let local = transform.inverse() * point;
        let (x, y) = (local.x - rect.x0, local.y - rect.y0);
        let slop = f64::from(self.scale).max(1.0);
        for (index, para) in laid.paras.iter().enumerate() {
            let (Some(paragraph), Some(source)) = (&para.laid, body.paragraphs.get(index)) else {
                continue;
            };
            let (px, py) = (x - para.x, y - para.y);
            if py < -slop || py > para.height + slop {
                continue;
            }
            let mut start = 0;
            for run in &source.runs {
                let end = start + run.text.len();
                if let Some(link) = &run.link {
                    let inside = paragraph.rects(start..end).iter().any(|r| {
                        px >= f64::from(r[0]) - slop
                            && px <= f64::from(r[2]) + slop
                            && py >= f64::from(r[1]) - slop
                            && py <= f64::from(r[3]) + slop
                    });
                    if inside {
                        return Some(link.clone());
                    }
                }
                start = end;
            }
        }
        None
    }

    /// The link under a point of the window (physical pixels) on the current
    /// slide: linked text first, then the shape under the point, topmost
    /// first. A shape that covers a linked one without a link of its own (a
    /// filled shape, a picture, a table) takes the click away from it; an
    /// empty text box or placeholder does not.
    fn link_under(&mut self, x: f64, y: f64) -> Option<Link> {
        if self.count() == 0 || x < self.strip_width() || self.preedit.is_some() {
            return None;
        }
        let point = Point::new(x, y);
        let presentation = self.presentation.clone();
        let slide = presentation.slides.get(self.current)?;
        let out_of_sight = self.show_hides_shape();
        for (index, shape) in slide.shapes.iter().enumerate().rev() {
            if shape.inherited || out_of_sight(index) {
                continue;
            }
            let in_shape = hits(self, shape, point);
            if !in_shape {
                continue;
            }
            if shape.table.is_some() {
                let rows = shape.table.as_ref().map_or(0, |t| t.rows.len());
                let columns = shape.table.as_ref().map_or(0, |t| t.columns.len());
                for r in 0..rows {
                    for c in 0..columns {
                        let linked = shape
                            .table
                            .as_ref()
                            .and_then(|t| t.rows[r].cells.get(c))
                            .and_then(|cell| cell.text.as_ref())
                            .is_some_and(has_links);
                        if linked && let Some(link) = self.text_link_at(index, Some((r, c)), point)
                        {
                            return Some(link);
                        }
                    }
                }
            } else if let Some(link) = self.text_link_at(index, None, point) {
                return Some(link);
            }
            if let Some(link) = &shape.link {
                return Some(link.clone());
            }
            // Something that is there to be seen or clicked covers what is
            // behind it.
            let solid = shape.fill.is_some()
                || shape.picture.is_some()
                || shape.table.is_some()
                || shape.chart.is_some()
                || shape.role == aster_slides::Role::Graphic;
            if solid {
                return None;
            }
        }
        None
    }

    /// What the link under a point is, and its tooltip; `None` where there
    /// is none. For the hint when the pointer rests on a link (the address,
    /// "Slide 3", the tooltip the file gives) and for the pointer's look.
    pub fn link_hint_at(&mut self, x: f64, y: f64) -> Option<LinkHint> {
        let link = self.link_under(x, y)?;
        Some(LinkHint {
            target: self.target_of(&link.kind),
            tooltip: link.tooltip.clone(),
        })
    }

    /// The target of the link under a point, see [`SlideView::link_hint_at`].
    pub fn link_at(&mut self, x: f64, y: f64) -> Option<LinkTarget> {
        self.link_hint_at(x, y).map(|hint| hint.target)
    }

    /// Carry out a link: going to a slide or stepping through the slides
    /// happens here; an address the window may open is handed back.
    pub fn follow_link(&mut self, target: &LinkTarget) -> LinkFollow {
        if self.preedit.is_some() {
            return LinkFollow::Done;
        }
        let last = self.count().saturating_sub(1);
        match target {
            LinkTarget::Address(url) => {
                // The allow-list is kept here as well as in `openable`: only
                // what the platform opens goes out.
                if aster_platform::links::is_openable(url) {
                    LinkFollow::Open(url.clone())
                } else {
                    LinkFollow::NotFollowed(url.clone())
                }
            }
            LinkTarget::Slide(index) if *index <= last && self.count() > 0 => {
                self.go_to(*index);
                LinkFollow::Done
            }
            LinkTarget::Slide(_) | LinkTarget::MissingSlide => LinkFollow::Missing,
            LinkTarget::Next => {
                if self.presenting {
                    match self.show_step(true) {
                        Some(_) => LinkFollow::Done,
                        None => LinkFollow::Ended,
                    }
                } else {
                    self.next_slide();
                    LinkFollow::Done
                }
            }
            LinkTarget::Previous => {
                if self.presenting {
                    self.show_step(false);
                } else {
                    self.previous_slide();
                }
                LinkFollow::Done
            }
            LinkTarget::First => {
                self.go_to(0);
                LinkFollow::Done
            }
            LinkTarget::Last => {
                self.go_to(last);
                LinkFollow::Done
            }
            LinkTarget::EndShow => {
                if self.presenting {
                    self.end_show();
                }
                LinkFollow::Ended
            }
            LinkTarget::Other(text) => LinkFollow::NotFollowed(text.clone()),
        }
    }

    /// Follow the link under a point, if there is one: `None` where there
    /// is none (the click is the caller's: a plain click in the editor, the
    /// next step in the show). The editor asks this on Cmd+click (Ctrl
    /// elsewhere), the show on every click.
    pub fn follow_link_at(&mut self, x: f64, y: f64) -> Option<LinkFollow> {
        let target = self.link_at(x, y)?;
        Some(self.follow_link(&target))
    }

    // --- Making and changing ---

    /// The text range the link command acts on, in the text being typed
    /// into: the selection; with a caret the whole link it is inside of,
    /// else the word at it.
    fn link_scope(&self) -> Option<LinkScope> {
        let Selection::Text {
            shape,
            cell,
            anchor,
            caret,
        } = self.selection
        else {
            return None;
        };
        let body = self.body(shape)?;
        if anchor != caret {
            return Some((shape, cell, anchor.min(caret), anchor.max(caret)));
        }
        if let Some((from, to)) = body.link_range(caret) {
            return Some((shape, cell, from, to));
        }
        let (from, to) = body.word_for_caret(caret);
        (from != to).then_some((shape, cell, from, to))
    }

    /// The shapes the link command acts on when shapes (and not text) are
    /// selected.
    fn link_shapes(&self) -> Vec<usize> {
        match &self.selection {
            Selection::Shape(_) | Selection::Shapes(_) | Selection::Objects { .. } => {
                let Some(slide) = self.presentation.slides.get(self.current) else {
                    return Vec::new();
                };
                self.selection
                    .shapes()
                    .into_iter()
                    .filter(|&i| slide.shapes.get(i).is_some_and(|s| !s.inherited))
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    /// What links the selected text or shapes have, for the menu and the
    /// dialog.
    pub fn link_state(&self) -> LinkState {
        if self.strip_focus {
            return LinkState::Unavailable;
        }
        let Some(slide) = self.presentation.slides.get(self.current) else {
            return LinkState::Unavailable;
        };
        let shapes = self.link_shapes();
        if !shapes.is_empty() {
            let links: Vec<&Option<Link>> = shapes.iter().map(|&i| &slide.shapes[i].link).collect();
            return combine(links.into_iter(), String::new());
        }
        let Some((shape, cell, from, to)) = self.link_scope() else {
            return LinkState::Unavailable;
        };
        let Some(body) = slide
            .shapes
            .get(shape)
            .and_then(|s| tables::text_of(s, cell))
        else {
            return LinkState::Unavailable;
        };
        let runs = body.runs_in(from, to);
        let text = body.text_in(from, to);
        // A run of nothing (an empty paragraph's end mark) has no link.
        combine(runs.into_iter().map(|r| &r.link), text)
    }

    /// Whether [`SlideView::set_link`] has something to act on: text (a
    /// selection, a caret in a word or in a link) or shapes.
    pub fn can_set_link(&self) -> bool {
        !matches!(self.link_state(), LinkState::Unavailable)
    }

    /// Whether the selection has a link to take off.
    pub fn can_remove_link(&self) -> bool {
        matches!(self.link_state(), LinkState::One { .. } | LinkState::Mixed)
    }

    /// Give the selected text or shapes a link, or with `None` take theirs
    /// off. `kind` is checked: an address must be a web or e-mail address
    /// ([`LinkKind::address`] makes one from what a person typed), a slide
    /// must be there; `Other` cannot be set. The tooltip is cleaned
    /// (one line, 255 characters). Returns whether anything changed.
    pub fn set_link(&mut self, kind: Option<LinkKind>, tooltip: Option<String>) -> bool {
        self.commit_preedit();
        if self.strip_focus {
            return false;
        }
        let link = match kind {
            None => None,
            Some(kind) => {
                let ok = match &kind {
                    LinkKind::Address(_) => kind.openable().is_some(),
                    LinkKind::Slide(id) => self.presentation.slide_index(*id).is_some(),
                    LinkKind::Other(_) => false,
                    _ => true,
                };
                if !ok {
                    return false;
                }
                Some(Link::new(kind).with_tooltip(tooltip))
            }
        };
        let shapes = self.link_shapes();
        if !shapes.is_empty() {
            let Some(slide) = self.presentation.slides.get(self.current) else {
                return false;
            };
            if shapes
                .iter()
                .all(|&i| shapes_link(slide.shapes.get(i)) == link.as_ref())
            {
                return false;
            }
            return self.edit(None, move |slide, _, _| {
                let mut changed = false;
                for &i in &shapes {
                    if let Some(shape) = slide.shapes.get_mut(i)
                        && shape.link != link
                    {
                        shape.link = link.clone();
                        changed = true;
                    }
                }
                changed
            });
        }
        let Some((shape, cell, from, to)) = self.link_scope() else {
            return false;
        };
        self.edit(None, move |slide, _, _| {
            let Some(body) = tables::text_of_mut(slide, shape, cell) else {
                return false;
            };
            let before: Vec<Option<Link>> = body
                .runs_in(from, to)
                .into_iter()
                .map(|r| r.link.clone())
                .collect();
            // A run that kept its own colour keeps it with the new link.
            let link = link.map(|mut l| {
                if let Some(Some(old)) = before.iter().find(|l| l.is_some()) {
                    l.own_color = old.own_color;
                }
                l
            });
            let changed = before.iter().any(|b| *b != link);
            body.set_link(from, to, link);
            changed
        })
    }

    // --- An address typed as text ---

    /// After text was typed or a paragraph ended: a web address (`http://`,
    /// `https://`, `www.`) just before the whitespace at the caret becomes a
    /// link, as its own step of undo. Returns whether it did.
    pub(super) fn auto_link(&mut self) -> bool {
        let Selection::Text {
            shape,
            cell,
            anchor,
            caret,
        } = self.selection
        else {
            return false;
        };
        if anchor != caret {
            return false;
        }
        let Some(body) = self.body(shape) else {
            return false;
        };
        // The word ends at the whitespace before the caret, or at the end of
        // the paragraph before when Return was pressed.
        let (para, end) = if caret.offset > 0 {
            let text = body.paragraphs.get(caret.para).map(|p| p.text());
            let Some(text) = text else { return false };
            match text[..caret.offset.min(text.len())].chars().next_back() {
                Some(c) if c.is_whitespace() && c != '\n' => {
                    (caret.para, caret.offset - c.len_utf8())
                }
                _ => return false,
            }
        } else if caret.para > 0 {
            (caret.para - 1, body.paragraphs[caret.para - 1].len())
        } else {
            return false;
        };
        let Some(paragraph) = body.paragraphs.get(para) else {
            return false;
        };
        let text = paragraph.text();
        let Some(range) = text.get(..end).and_then(address_before) else {
            return false;
        };
        let word = &text[range.clone()];
        let Ok(kind) = LinkKind::address(word) else {
            return false;
        };
        // Not over text that has a link already.
        if (range.start..range.end).any(|at| paragraph.link_at(at).is_some()) {
            return false;
        }
        let (from, to) = (
            TextPos::new(para, range.start),
            TextPos::new(para, range.end),
        );
        self.edit(None, move |slide, _, _| {
            let Some(body) = tables::text_of_mut(slide, shape, cell) else {
                return false;
            };
            body.set_link(from, to, Some(Link::new(kind)));
            true
        })
    }
}

fn shapes_link(shape: Option<&Shape>) -> Option<&Link> {
    shape.and_then(|s| s.link.as_ref())
}

/// One state out of the links of several runs or shapes.
fn combine<'a>(mut links: impl Iterator<Item = &'a Option<Link>>, text: String) -> LinkState {
    let Some(first) = links.next() else {
        return LinkState::None;
    };
    if links.any(|l| l != first) {
        return LinkState::Mixed;
    }
    match first {
        Some(link) => LinkState::One {
            link: link.clone(),
            text,
        },
        None => LinkState::None,
    }
}
