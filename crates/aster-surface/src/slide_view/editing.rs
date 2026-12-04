//! Editing the slide on screen: selecting, moving and resizing shapes,
//! typing into their text with an input method, formatting, inserting
//! shapes and pictures, adding, copying, moving and deleting slides, and
//! undoing all of it.
//!
//! A click on a shape selects it; a drag moves it, a drag on one of its
//! handles resizes it (Shift keeps its proportions). A click that does not
//! move on a text box, a placeholder or a shape already selected puts the
//! caret where it was; a double click selects a word, a triple click a
//! paragraph. Every change is one step of the history; typed characters
//! join the step before them while the caret stays in the same text.

pub(super) mod clipboard;
pub use boxopts::BoxOptions;
pub use bullets::{BulletChoice, BulletState, IndentState, NUMBER_SCHEMES};
pub use charfmt::{CharState, Strike};
mod cancel;
mod crop;
pub(crate) use crop::CropMode;
pub use crop::{CropHandle, CropHandleKind};
pub use picture::{PictureBytes, PictureError};
mod context;
mod links;
pub use context::{ContextHit, GroupRefusal};
pub use deck::{BackgroundState, SlideSelect};
mod text_clip;
pub use links::{LinkFollow, LinkHint, LinkState, LinkTarget};
pub use multi::AlignEdge;
mod boxopts;
mod bullets;
mod charfmt;
mod connector_hit;
mod deck;
mod drag_state;
mod fresh_box;
mod guides;
mod looks;
mod multi;
mod pending;
mod picture;
mod picture_look;
mod place;
mod slide_commands;
mod targets;
pub use guides::GuideDrag;
mod snap;
mod snapping;
pub(crate) use fresh_box::FreshBox;
pub(crate) use pending::PendingFormat;
pub(crate) use snapping::SnapState;
pub use snapping::{REACH as SNAP_REACH, SNAP_LINE_COLOR};
#[cfg(test)]
mod tests_assist;
#[cfg(test)]
mod tests_batch2;
#[cfg(test)]
mod tests_context;
#[cfg(test)]
mod tests_crop;
#[cfg(test)]
mod tests_deck;
#[cfg(test)]
mod tests_fields;
#[cfg(test)]
mod tests_fills_more;
#[cfg(test)]
mod tests_fresh_box;
#[cfg(test)]
mod tests_glue;
#[cfg(test)]
mod tests_group_resize;
#[cfg(test)]
mod tests_groups;
#[cfg(test)]
mod tests_guides;
#[cfg(test)]
mod tests_links;
#[cfg(test)]
mod tests_pending;
#[cfg(test)]
mod tests_picture;
#[cfg(test)]
mod tests_place;
#[cfg(test)]
mod tests_seams;
#[cfg(test)]
mod tests_seams_more;
#[cfg(test)]
mod tests_seams_scale;
#[cfg(test)]
mod tests_seams_tables;
#[cfg(test)]
mod tests_show_links;
#[cfg(test)]
mod tests_size_text;
#[cfg(test)]
mod tests_snap;
#[cfg(test)]
mod tests_text_clip;
#[cfg(test)]
mod tests_text_h;
#[cfg(test)]
mod tests_vertical;
#[cfg(test)]
mod tests_window;
#[cfg(test)]
mod tests_word_caret;
#[cfg(test)]
mod tests_x2;
#[cfg(test)]
mod tests_x_deck;
#[cfg(test)]
mod tests_x_group;
#[cfg(test)]
mod tests_x_ids;
#[cfg(test)]
mod tests_x_look;
#[cfg(test)]
mod tests_x_media;
#[cfg(test)]
mod tests_x_pointer;

use std::sync::Arc;

mod assist;
mod body;
mod find;
mod formats;
#[cfg(test)]
mod tests_cross;
#[cfg(test)]
mod text_tests;

pub use assist::SlideEdit;
pub(crate) use find::SearchState;
pub use find::{FindOptions, Match, MatchPlace, SlideText, TextAddress, slide_texts};
pub use tables::CellMargins;
pub(in crate::slide_view) use tables::origins as tables_origins;

use aster_slides::edit::{LINE_BREAK, TextPos};
use aster_slides::{
    Align as SlideAlign, Anchor, Arrow, ArrowKind, ArrowSize, Fill, Frame, Geometry, LineSpacing,
    List, Object, Outline, ParaSpace, Paragraph, Picture, Pose, Role, Shape, Slide, TextBody,
};
use vello_cpu::kurbo::{Affine, Point, Rect, Shape as _, Stroke, Vec2};

use super::{LaidPara, LaidShape, SlideView, color, shape_transform, shapes, simple};
use crate::text_surface::ImeEvent;
use aster_text::Align;

mod glue;
mod grouped;
mod groups;
pub use glue::SnapTarget;
mod tables;
mod text_space;

/// What is selected on the current slide.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Selection {
    #[default]
    None,
    /// A shape, by index into the slide's shapes.
    Shape(usize),
    /// Two or more shapes, by index into the slide's shapes, ascending.
    /// Built with [`Selection::of`].
    Shapes(Vec<usize>),
    /// The caret, or a range from `anchor` to `caret`, in a shape's text;
    /// for a table, in the text of the cell `cell` (row, column).
    Text {
        shape: usize,
        cell: Option<(usize, usize)>,
        anchor: TextPos,
        caret: TextPos,
    },
    /// A range of cells of a table, from the cell `anchor` to the cell
    /// `head` (row, column; merged cells are included whole).
    Cells {
        shape: usize,
        anchor: (usize, usize),
        head: (usize, usize),
    },
    /// One or more groups of shapes, perhaps with other shapes: `groups`
    /// are the selected groups (ascending ids; never one inside another),
    /// `shapes` every shape of the selection, those in the groups too
    /// (ascending). Built with [`SlideView::select_objects`]; a selection
    /// of shapes only is a [`Selection::Shape`] or [`Selection::Shapes`].
    Objects {
        shapes: Vec<usize>,
        groups: Vec<u32>,
    },
}

impl Selection {
    /// The one selected shape; `None` for nothing or for several, and for
    /// groups.
    pub fn shape(&self) -> Option<usize> {
        match self {
            Selection::None | Selection::Shapes(_) | Selection::Objects { .. } => None,
            Selection::Shape(shape)
            | Selection::Text { shape, .. }
            | Selection::Cells { shape, .. } => Some(*shape),
        }
    }

    /// The selection of exactly these shapes (in any order, duplicates
    /// allowed): nothing, one shape, or several.
    pub fn of(mut shapes: Vec<usize>) -> Selection {
        shapes.sort_unstable();
        shapes.dedup();
        match shapes.len() {
            0 => Selection::None,
            1 => Selection::Shape(shapes[0]),
            _ => Selection::Shapes(shapes),
        }
    }

    /// Every selected shape, in drawing order: one for a shape or a caret
    /// in its text. Commands that act on shapes (fill, outline, order,
    /// align) take their shapes from here, so that they follow a selection
    /// of several shapes. For groups: the shapes in them.
    pub fn shapes(&self) -> Vec<usize> {
        match self {
            Selection::Shapes(shapes) | Selection::Objects { shapes, .. } => shapes.clone(),
            _ => self.shape().into_iter().collect(),
        }
    }
}

/// The pointer's look over a point of the view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cursor {
    Default,
    Text,
    Move,
    /// Resizing: left-right, up-down, and the two diagonals.
    ResizeX,
    ResizeY,
    ResizeDown,
    ResizeUp,
    /// Over the rotation handle.
    Rotate,
    /// Over a crop handle (crop mode): along the same directions as the
    /// resize cursors.
    CropX,
    CropY,
    CropDown,
    CropUp,
    /// Over a yellow adjust handle of a shape.
    Adjust,
    /// Over an end of a connector (it can be glued to a shape).
    Connector,
    /// Over a drawing guide: a vertical line moves left and right, a
    /// horizontal one up and down.
    GuideVertical,
    GuideHorizontal,
}

/// Shapes the toolbar inserts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewShape {
    TextBox,
    Rect,
    RoundRect,
    Ellipse,
    Line,
    Triangle,
    RightArrow,
    /// A line with an arrowhead at its end.
    Arrow,
    /// Any preset shape `aster_shapes::is_preset` knows, by its name
    /// (`star5`, `wedgeRectCallout`, `bentConnector3` ...). `insert_shape`
    /// refuses a name that has no outline. An elbow or curved connector is a
    /// line: no fill, no text.
    Preset(&'static str),
}

/// A formatting command.
#[derive(Clone, Debug, PartialEq)]
pub enum TextFormat {
    Bold,
    Italic,
    Underline,
    Strike,
    Size(f32),
    /// One step up or down the usual sizes.
    SizeStep(bool),
    /// `None`: the colour the text inherits.
    Color(Option<[u8; 4]>),
    Align(SlideAlign),
    Bullets,
    Numbering,
    /// One outline level deeper or shallower.
    Indent(bool),
    /// The spacing of the lines of the paragraphs: `Percent(1.5)` is one
    /// and a half lines, `Points(24.0)` exactly 24 points.
    LineSpacing(LineSpacing),
    /// Space before and after the paragraphs, points.
    SpaceBefore(f32),
    SpaceAfter(f32),
    /// A typeface for the Latin and East Asian text of the range.
    Font(String),
    /// Toggle raising the text (30 percent) or lowering it (25 percent).
    Superscript,
    Subscript,
}

/// How the text the toolbar acts on looks.
#[derive(Clone, Debug, PartialEq)]
pub struct TextLook {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub size: f32,
    pub color: Option<[u8; 4]>,
    pub align: SlideAlign,
    pub bullets: bool,
    pub numbered: bool,
    /// Of the paragraphs of the range; `None` when they differ.
    pub line_spacing: Option<LineSpacing>,
    pub space_before: Option<ParaSpace>,
    pub space_after: Option<ParaSpace>,
    /// The typeface as drawn, theme fonts worked out; `None` when the text
    /// has several.
    pub font: Option<String>,
    pub superscript: bool,
    pub subscript: bool,
}

/// Font sizes the size buttons step through, as PowerPoint's.
const SIZES: [f32; 22] = [
    8.0, 9.0, 10.0, 10.5, 11.0, 12.0, 14.0, 16.0, 18.0, 20.0, 24.0, 28.0, 32.0, 36.0, 40.0, 44.0,
    48.0, 54.0, 60.0, 66.0, 72.0, 96.0,
];

/// Which handle of a selected shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Handle {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
}

impl Handle {
    const ALL: [Handle; 8] = [
        Handle::TopLeft,
        Handle::Top,
        Handle::TopRight,
        Handle::Right,
        Handle::BottomRight,
        Handle::Bottom,
        Handle::BottomLeft,
        Handle::Left,
    ];

    /// Where on the frame, as shares of its width and height.
    fn at(self) -> (f64, f64) {
        match self {
            Handle::TopLeft => (0.0, 0.0),
            Handle::Top => (0.5, 0.0),
            Handle::TopRight => (1.0, 0.0),
            Handle::Right => (1.0, 0.5),
            Handle::BottomRight => (1.0, 1.0),
            Handle::Bottom => (0.5, 1.0),
            Handle::BottomLeft => (0.0, 1.0),
            Handle::Left => (0.0, 0.5),
        }
    }

    fn cursor(self) -> Cursor {
        match self {
            Handle::Top | Handle::Bottom => Cursor::ResizeY,
            Handle::Left | Handle::Right => Cursor::ResizeX,
            Handle::TopLeft | Handle::BottomRight => Cursor::ResizeDown,
            Handle::TopRight | Handle::BottomLeft => Cursor::ResizeUp,
        }
    }
}

/// A press of the pointer being followed.
#[derive(Clone, Debug)]
pub(crate) enum Drag {
    /// On a shape, not moved yet: a move if it moves, else a click.
    Pending {
        shape: usize,
        from: Point,
        was_selected: bool,
        text_at: Option<TextPos>,
    },
    Move {
        shape: usize,
        from: Point,
        frame: Frame,
        before: Box<Slide>,
    },
    Resize {
        shape: usize,
        handle: Handle,
        from: Point,
        frame: Frame,
        before: Box<Slide>,
    },
    /// Turning a shape by its rotation handle.
    Rotate { shape: usize, before: Box<Slide> },
    /// A yellow adjust handle (number `handle` of the shape's list) being
    /// dragged (see `glue.rs`).
    Adjust {
        shape: usize,
        handle: usize,
        before: Box<Slide>,
    },
    /// One end of a connector being dragged: it snaps to the connection
    /// sites of shapes near it (see `glue.rs`).
    End {
        shape: usize,
        end: usize,
        before: Box<Slide>,
        /// The site it would be glued to, and the sites showing (shape,
        /// their points on the slide).
        snapped: Option<SnapTarget>,
        shown: Vec<(usize, Vec<(f64, f64)>)>,
    },
    /// Selecting text: `clicks` is 1 for characters, 2 for words and 3 for
    /// paragraphs, and `origin` the range the press selected.
    Text {
        shape: usize,
        clicks: u32,
        origin: (TextPos, TextPos),
    },
    /// A press in a cell of a table: the caret in it, or a range of cells
    /// once the pointer leaves it.
    Cells {
        shape: usize,
        from: (usize, usize),
        clicks: u32,
        origin: (TextPos, TextPos),
    },
    /// A line between columns or rows of a table being dragged.
    Border {
        shape: usize,
        /// Row lines or column lines, and the row or column above or left
        /// of the line.
        rows: bool,
        index: usize,
        from: Point,
        before: Box<Slide>,
    },
    /// A thumbnail, perhaps being dragged to another place.
    Slide { from: usize, y: f64, moving: bool },
    /// Several shapes selected, a press on one of them: they all move when
    /// the pointer does; a click that does not move selects `collapse`
    /// alone.
    Many {
        from: Point,
        frames: Vec<(usize, Frame)>,
        before: Box<Slide>,
        moved: bool,
        collapse: Option<usize>,
        /// The boxes of the selected groups (and the groups in them), which
        /// move with their shapes.
        groups: Vec<(u32, Frame)>,
        /// What a click that does not move selects instead (a shape inside
        /// the selected group, say), when set; it goes before `collapse`.
        then: Option<Selection>,
    },
    /// Resizing the box around a group or around several shapes by one of
    /// its handles (see `groups.rs`).
    Box {
        handle: Handle,
        from: Point,
        /// The box when the press began, and what is in it.
        pose: Pose,
        objects: Vec<Object>,
        /// The group, when the box is one group's.
        group: Option<u32>,
        before: Box<Slide>,
    },
    /// Turning a group by its rotation handle.
    BoxRotate { group: u32, before: Box<Slide> },
    /// A rubber band from an empty place: it selects `base` and the shapes
    /// it touches.
    Band {
        from: Point,
        to: Point,
        base: Vec<usize>,
        moved: bool,
    },
}

#[derive(Clone, Debug)]
enum Change {
    /// One slide, by index, before and after.
    Slide(usize, Box<Slide>, Box<Slide>),
    /// The whole list of slides.
    Deck(Vec<Slide>, Vec<Slide>),
    /// The whole presentation: its size, layouts and slides.
    Whole(Box<Presentation>, Box<Presentation>),
    /// The drawing guides, before and after.
    Guides(Vec<aster_slides::Guide>, Vec<aster_slides::Guide>),
}

#[derive(Clone, Debug)]
struct Step {
    change: Change,
    before: (usize, Selection),
    after: (usize, Selection),
    /// Typing into this slide and shape (`usize::MAX` for the notes):
    /// more typing there joins this step.
    typing: Option<(usize, usize)>,
}

/// Steps to undo and redo, and where the file was saved.
#[derive(Debug)]
pub(crate) struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// The number of steps to undo the saved state had; `None` when it can
    /// no longer be reached.
    saved: Option<usize>,
    /// Counts every change of the presentation: a recovery record notes the
    /// one it holds.
    version: u64,
    /// For steps that changed the list of slides: where in `undo` the step
    /// is and which slides the strip had selected when it began, which an
    /// undo of it brings back.
    strips: Vec<(usize, std::collections::BTreeSet<usize>)>,
}

impl Default for History {
    fn default() -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            saved: Some(0),
            version: 0,
            strips: Vec::new(),
        }
    }
}

/// How far a press may move and still be a click, logical pixels.
const CLICK_SLOP: f64 = 3.0;
/// Handle size and how near the pointer must be, logical pixels.
const HANDLE: f64 = 7.0;
/// Inches to EMU.
const INCH: f64 = 914_400.0;

impl SlideView {
    // --- State the shell asks about ---

    pub fn selection(&self) -> &Selection {
        &self.selection
    }

    /// Where a point of the current slide (EMU) is on the view, physical
    /// pixels.
    pub fn screen_point(&self, x: i64, y: i64) -> (f64, f64) {
        let (page, per) = self.page();
        (page.x0 + x as f64 * per, page.y0 + y as f64 * per)
    }

    /// Select shape `index` of the current slide, as a click would.
    pub fn select_shape(&mut self, index: usize) {
        self.leave_crop();
        self.leave_text();
        self.selection = self.valid(Selection::Shape(index));
        self.prune_fresh_box(false);
        self.touch();
    }

    pub fn is_editing_text(&self) -> bool {
        matches!(self.selection, Selection::Text { .. })
    }

    /// The thumbnails have the keyboard.
    pub fn strip_has_focus(&self) -> bool {
        self.strip_focus
    }

    pub fn can_undo(&self) -> bool {
        !self.history.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.history.redo.is_empty()
    }

    /// Changed since read or last saved.
    pub fn is_modified(&self) -> bool {
        self.history.saved != Some(self.history.undo.len())
    }

    /// How many steps there are to undo: a save remembers it.
    pub fn depth(&self) -> usize {
        self.history.undo.len()
    }

    /// What was saved is the state `depth` steps in.
    pub fn mark_saved_at(&mut self, depth: usize) {
        self.history.saved = Some(depth);
    }

    /// The presentation has changes no file has (it came back from a
    /// recovery record).
    pub fn mark_unsaved(&mut self) {
        self.history.saved = None;
    }

    /// Changes with every edit, undo and redo.
    pub fn version(&self) -> u64 {
        self.history.version
    }

    /// The presentation is now as saved: undo steps of the file before stay,
    /// but the file is a new starting point.
    pub fn replace_presentation(&mut self, presentation: Arc<Presentation>) {
        self.cropping = None;
        self.presentation = presentation;
        self.search.forget_positions();
        if !self.presentation.has_slide_ids() {
            Arc::make_mut(&mut self.presentation).assign_slide_ids();
        }
        self.forget(None);
    }

    // --- Undo ---

    pub fn undo(&mut self) -> bool {
        self.commit_preedit();
        self.leave_crop();
        let Some(step) = self.history.undo.pop() else {
            return false;
        };
        self.history.version += 1;
        self.restore(&step.change, true);
        self.current = step.before.0.min(self.count().saturating_sub(1));
        self.selection = self.valid(step.before.1.clone());
        self.history.redo.push(step);
        self.after_history();
        self.restore_strip(self.history.undo.len());
        true
    }

    pub fn redo(&mut self) -> bool {
        self.commit_preedit();
        self.leave_crop();
        let Some(step) = self.history.redo.pop() else {
            return false;
        };
        self.history.version += 1;
        self.restore(&step.change, false);
        self.current = step.after.0.min(self.count().saturating_sub(1));
        self.selection = self.valid(step.after.1.clone());
        self.history.undo.push(step);
        self.after_history();
        true
    }

    fn after_history(&mut self) {
        self.reset_slide_selection();
        self.drag = None;
        self.goal_x = None;
        self.forget(None);
        self.clamp_strip();
    }

    fn restore(&mut self, change: &Change, undo: bool) {
        let presentation = Arc::make_mut(&mut self.presentation);
        match change {
            Change::Slide(index, before, after) => {
                if let Some(slide) = presentation.slides.get_mut(*index) {
                    *slide = if undo {
                        (**before).clone()
                    } else {
                        (**after).clone()
                    };
                }
            }
            Change::Deck(before, after) => {
                presentation.slides = if undo { before.clone() } else { after.clone() };
            }
            Change::Whole(before, after) => {
                *presentation = if undo {
                    (**before).clone()
                } else {
                    (**after).clone()
                };
            }
            Change::Guides(before, after) => {
                presentation.guides = if undo { before.clone() } else { after.clone() };
            }
        }
    }

    /// A selection that still points at something on the current slide.
    fn valid(&self, selection: Selection) -> Selection {
        let Some(slide) = self.presentation.slides.get(self.current) else {
            return Selection::None;
        };
        match selection {
            Selection::Shape(i) if i < slide.shapes.len() => selection,
            Selection::Shapes(list) => Selection::of(
                list.into_iter()
                    .filter(|&i| i < slide.shapes.len())
                    .collect(),
            ),
            Selection::Objects { shapes, groups } => groups::valid_objects(slide, shapes, groups),
            Selection::Text {
                shape,
                cell,
                anchor,
                caret,
            } => match slide
                .shapes
                .get(shape)
                .and_then(|s| tables::text_of(s, cell))
            {
                Some(body) => Selection::Text {
                    shape,
                    cell,
                    anchor: body.clamp(anchor),
                    caret: body.clamp(caret),
                },
                None => Selection::None,
            },
            Selection::Cells {
                shape,
                anchor,
                head,
            } => match slide.shapes.get(shape).and_then(|s| s.table.as_ref()) {
                Some(table) => {
                    let (rows, cols) = (table.rows.len(), table.columns.len());
                    if rows == 0 || cols == 0 {
                        return Selection::None;
                    }
                    let clamp = |(r, c): (usize, usize)| (r.min(rows - 1), c.min(cols - 1));
                    Selection::Cells {
                        shape,
                        anchor: clamp(anchor),
                        head: clamp(head),
                    }
                }
                None => Selection::None,
            },
            _ => Selection::None,
        }
    }

    fn push(&mut self, step: Step) {
        let history = &mut self.history;
        if history
            .saved
            .is_some_and(|saved| saved > history.undo.len())
        {
            history.saved = None;
        }
        history.redo.clear();
        let at = history.undo.len();
        history.strips.retain(|(k, _)| *k < at);
        history.undo.push(step);
        history.version += 1;
    }

    /// Change the current slide in one step. `f` returns whether it changed
    /// anything. `typing` joins the step before when that was typing into
    /// the same shape.
    pub(super) fn edit(
        &mut self,
        typing: Option<usize>,
        f: impl FnOnce(&mut Slide, &mut Selection, (i64, i64)) -> bool,
    ) -> bool {
        self.leave_crop();
        self.drop_pending();
        let index = self.current;
        let Some(before) = self.presentation.slides.get(index).cloned() else {
            return false;
        };
        let size = self.presentation.size;
        let mut selection = self.selection.clone();
        let mut slide = before.clone();
        if !f(&mut slide, &mut selection, size) {
            return false;
        }
        // Groups follow their members and connectors the shapes they are
        // glued to.
        slide.settle_after_edit(&before, None);
        // A slide that is written anyway gets the text its fields show
        // into the text they cache.
        let number = index as u32 + self.presentation.first_slide_number;
        aster_slides::fields::refresh_cached(&mut slide, number, &self.field_clock());
        Arc::make_mut(&mut self.presentation).slides[index] = slide;
        let selection_before = std::mem::replace(&mut self.selection, selection);
        if let Some(shape) = self.selection.shape() {
            self.grow(index, shape);
        }
        self.fit_changed(index, &before);
        let after = self.presentation.slides[index].clone();
        let typing = typing.map(|shape| (index, shape));
        let history = &mut self.history;
        let joins = typing.is_some()
            && history.redo.is_empty()
            && history.saved != Some(history.undo.len())
            && history.undo.last().is_some_and(|last| {
                last.typing == typing && matches!(last.change, Change::Slide(i, ..) if i == index)
            });
        if joins && let Some(last) = history.undo.last_mut() {
            history.version += 1;
            if let Change::Slide(_, _, then) = &mut last.change {
                **then = after;
            }
            last.after = (index, self.selection.clone());
        } else {
            self.push(Step {
                change: Change::Slide(index, Box::new(before), Box::new(after)),
                before: (index, selection_before),
                after: (index, self.selection.clone()),
                typing,
            });
        }
        self.forget(Some(index));
        true
    }

    /// Change the list of slides in one step; `f` may move to another slide.
    pub(super) fn edit_deck(
        &mut self,
        f: impl FnOnce(&mut Vec<Slide>, &mut usize) -> bool,
    ) -> bool {
        self.commit_preedit();
        self.leave_crop();
        let before = self.presentation.slides.clone();
        let mut slides = before.clone();
        let mut current = self.current;
        if !f(&mut slides, &mut current) {
            return false;
        }
        // Slides new to the deck get an id, and the links to slides that are
        // gone go with them, in this same step.
        aster_slides::link::assign_ids(&mut slides);
        let kept: std::collections::HashSet<u64> = slides.iter().map(|s| s.id).collect();
        let gone: std::collections::HashSet<u64> = before
            .iter()
            .map(|s| s.id)
            .filter(|id| *id != 0 && !kept.contains(id))
            .collect();
        aster_slides::link::drop_links_to(&mut slides, &gone);
        // Slides the edit changed (or made) are written anyway: what their
        // fields show goes into the text they cache; the others stay as
        // they are.
        {
            let old: std::collections::HashMap<u64, &Slide> = before
                .iter()
                .filter(|s| s.id != 0)
                .map(|s| (s.id, s))
                .collect();
            let first = self.presentation.first_slide_number;
            let clock = self.field_clock();
            for (i, slide) in slides.iter_mut().enumerate() {
                if old.get(&slide.id).is_none_or(|was| **was != *slide) {
                    aster_slides::fields::refresh_cached(slide, i as u32 + first, &clock);
                }
            }
        }
        let from = (self.current, self.selection.clone());
        let strip = self.slides_selected.clone();
        Arc::make_mut(&mut self.presentation).slides = slides.clone();
        self.current = current.min(slides.len().saturating_sub(1));
        self.selection = Selection::None;
        self.push(Step {
            change: Change::Deck(before, slides),
            before: from,
            after: (self.current, Selection::None),
            typing: None,
        });
        // An undo of this brings back the slides the strip had selected.
        let at = self.history.undo.len() - 1;
        self.history.strips.push((at, strip));
        self.after_history();
        // Keep the current thumbnail in view.
        let current = self.current;
        self.current = usize::MAX;
        self.go_to(current);
        self.current = current;
        true
    }

    /// Change the whole presentation (its size, layouts, slides) in one
    /// step; `f` returns whether it changed anything.
    fn edit_whole(&mut self, f: impl FnOnce(&mut Presentation) -> bool) -> bool {
        self.commit_preedit();
        self.leave_crop();
        let before = (*self.presentation).clone();
        let mut after = before.clone();
        if !f(&mut after) {
            return false;
        }
        let from = (self.current, self.selection.clone());
        self.presentation = Arc::new(after.clone());
        self.current = self.current.min(after.slides.len().saturating_sub(1));
        self.push(Step {
            change: Change::Whole(Box::new(before), Box::new(after)),
            before: from,
            after: (self.current, self.selection.clone()),
            typing: None,
        });
        self.selection = self.valid(self.selection.clone());
        self.after_history();
        true
    }

    /// A text box that fits its text takes the height of it.
    fn grow(&mut self, index: usize, shape: usize) {
        let Some(found) = self.presentation.slides[index].shapes.get(shape) else {
            return;
        };
        if found.table.is_some() {
            self.grow_table(index, shape);
            return;
        }
        if !found.text.as_ref().is_some_and(|b| b.grow) {
            return;
        }
        // Laid out as precisely as the shrink fit is, along the lines'
        // direction and with the columns the body has.
        let mut grown = found.clone();
        body::grow_to_fit(&mut self.shaper, &mut grown);
        if grown.frame != found.frame {
            let slide = &mut Arc::make_mut(&mut self.presentation).slides[index];
            slide.shapes[shape].frame = grown.frame;
        }
    }

    // --- Geometry ---

    /// The current slide's page and its pixels per EMU.
    fn page(&self) -> (Rect, f64) {
        let page = self.page_rect();
        (page, page.width() / self.presentation.size.0.max(1) as f64)
    }

    fn frame_rect(frame: &Frame, page: Rect, per: f64) -> Rect {
        Rect::new(
            page.x0 + frame.x as f64 * per,
            page.y0 + frame.y as f64 * per,
            page.x0 + (frame.x + frame.width) as f64 * per,
            page.y0 + (frame.y + frame.height) as f64 * per,
        )
    }

    /// A shape's rectangle on screen and its rotation and flips.
    pub(super) fn placed(&self, shape: &Shape) -> (Rect, Affine) {
        let (page, per) = self.page();
        let rect = Self::frame_rect(&shape.frame, page, per);
        (rect, shape_transform(shape, rect))
    }

    /// The shape of the current slide under a point, topmost first. Shapes
    /// of the layout and master cannot be picked.
    fn shape_at(&self, point: Point) -> Option<usize> {
        let slide = self.presentation.slides.get(self.current)?;
        let s = self.s();
        slide
            .shapes
            .iter()
            .enumerate()
            .rev()
            .find_map(|(i, shape)| {
                if shape.inherited {
                    return None;
                }
                let (rect, transform) = self.placed(shape);
                let local = transform.inverse() * point;
                let hit = if shape.geometry == Geometry::Line {
                    let (a, b) = (Point::new(rect.x0, rect.y0), Point::new(rect.x1, rect.y1));
                    distance_to_segment(local, a, b) <= 5.0 * s
                } else if let Some(near) = connector_hit::distance(shape, rect, local) {
                    near <= 5.0 * s
                } else {
                    rect.inflate(2.0 * s, 2.0 * s).contains(local)
                };
                hit.then_some(i)
            })
    }

    fn handles(&self, shape: &Shape) -> Vec<(Handle, Point)> {
        let (rect, transform) = self.placed(shape);
        let list: &[Handle] = if shape.geometry.is_line() {
            &[Handle::TopLeft, Handle::BottomRight]
        } else {
            &Handle::ALL
        };
        list.iter()
            .map(|handle| {
                let (fx, fy) = handle.at();
                let local = Point::new(rect.x0 + rect.width() * fx, rect.y0 + rect.height() * fy);
                (*handle, transform * local)
            })
            .collect()
    }

    fn handle_at(&self, point: Point) -> Option<(usize, Handle)> {
        let shape = self.selection.shape()?;
        let found = self
            .presentation
            .slides
            .get(self.current)?
            .shapes
            .get(shape)?;
        let reach = HANDLE * self.s();
        self.handles(found)
            .into_iter()
            .find(|(_, at)| (*at - point).hypot() <= reach)
            .map(|(handle, _)| (shape, handle))
    }

    /// The layout of a shape's text as drawn, with the composition when
    /// it is being typed into.
    fn text_layout(&mut self, shape: usize, cell: Option<(usize, usize)>) -> Option<LaidShape> {
        let (_, per) = self.page();
        let presentation = self.presentation.clone();
        let found = presentation.slides.get(self.current)?.shapes.get(shape)?;
        let body = tables::text_of(found, cell)?;
        let shown = self.shown_body(shape, cell, body);
        let (texts, paras) = match cell {
            Some(at) => {
                let rect = self.cell_rect(shape, at)?;
                let direction = self.text_direction_of(shape, cell);
                super::table_layout::lay_out_cell_text(
                    &mut self.shaper,
                    &shown,
                    direction,
                    (rect.width(), rect.height()),
                    per,
                )
            }
            None => shapes::lay_out_shape_text(&mut self.shaper, found, &shown, per),
        };
        Some(LaidShape {
            index: shape,
            texts,
            paras,
            label: None,
            cells: Vec::new(),
            grid: None,
            visible: true,
        })
    }

    /// The body as shown: with the composition at the caret, underlined.
    fn shown_body(&self, shape: usize, cell: Option<(usize, usize)>, body: &TextBody) -> TextBody {
        let mut shown = body.clone();
        shown.ensure_paragraph();
        if let (
            Some((text, _)),
            Selection::Text {
                shape: s,
                cell: c,
                caret,
                ..
            },
        ) = (&self.preedit, &self.selection)
            && *s == shape
            && *c == cell
        {
            let end = shown.insert(*caret, &text.replace('\n', " "));
            shown.format(*caret, end, |run| run.underline = true);
        }
        shown
    }

    /// The caret position in the shown text: after the composition's own
    /// caret when composing.
    fn shown_caret(&self, caret: TextPos) -> TextPos {
        match &self.preedit {
            Some((text, cursor)) => TextPos::new(
                caret.para,
                caret.offset + cursor.map_or(text.len(), |(start, _)| start),
            ),
            None => caret,
        }
    }

    /// The text position under a point in a shape's text.
    fn text_at(&mut self, shape: usize, point: Point) -> Option<TextPos> {
        self.text_at_in(shape, None, point)
    }

    /// The text position under a point in a shape's text or in a table
    /// cell's.
    pub(super) fn text_at_in(
        &mut self,
        shape: usize,
        cell: Option<(usize, usize)>,
        point: Point,
    ) -> Option<TextPos> {
        let laid = self.text_layout(shape, cell)?;
        let presentation = self.presentation.clone();
        let found = presentation.slides.get(self.current)?.shapes.get(shape)?;
        // The text turns with the shape (or the way the cell says) but is
        // not mirrored.
        let (rect, transform) = self.text_space(shape, cell)?;
        let local = transform.inverse() * point;
        let (x, y) = (local.x - rect.x0, local.y - rect.y0);
        let body = tables::text_of(found, cell)?;
        let para = laid.paras.get(text_space::piece_at(&laid.paras, x, y)?)?;
        let offset = match &para.laid {
            Some(paragraph) => paragraph.offset_at((x - para.x) as f32, (y - para.y) as f32),
            None => 0,
        };
        Some(body.clamp(TextPos::new(para.index, offset)))
    }

    /// Where the caret is drawn: x, top and height in the shape's frame.
    fn caret_box(para: &LaidPara, offset: usize) -> (f64, f64, f64) {
        let Some(paragraph) = &para.laid else {
            let x = match para.align {
                SlideAlign::Center => para.x + para.width / 2.0,
                SlideAlign::Right => para.x + para.width,
                _ => para.x,
            };
            return (x, para.y, para.height);
        };
        let text = paragraph.text();
        let offset = offset.min(text.len());
        let next = text[offset..]
            .chars()
            .next()
            .map(|c| offset..offset + c.len_utf8());
        // Before a line break the caret ends the line it breaks.
        let next = next.filter(|r| &text[r.clone()] != "\n");
        let (x, y, h) = match next.and_then(|r| paragraph.rects(r).into_iter().next()) {
            Some([x0, y0, _, y1]) => (x0, y0, y1 - y0),
            None => match paragraph.rects(0..offset).last() {
                Some([_, y0, x1, y1]) if !text[..offset].ends_with('\n') => (*x1, *y0, y1 - y0),
                _ => {
                    // After a line break: the start of the next line.
                    let line = paragraph
                        .lines()
                        .iter()
                        .find(|l| {
                            l.clusters.is_empty()
                                || paragraph
                                    .line_ranges()
                                    .iter()
                                    .any(|r| r.start >= offset && r.start == offset)
                        })
                        .or_else(|| paragraph.lines().last());
                    match line {
                        Some(line) => (line.left, line.top, line.height),
                        None => (0.0, 0.0, para.height as f32),
                    }
                }
            },
        };
        (para.x + f64::from(x), para.y + f64::from(y), f64::from(h))
    }

    // --- The pointer ---

    /// A press of the main button, physical pixels. `clicks` counts a
    /// double or triple click. Returns whether anything changed.
    pub fn press(&mut self, x: f64, y: f64, shift: bool, clicks: u32) -> bool {
        self.press_with(x, y, shift, false, clicks)
    }

    /// [`SlideView::press`] with `toggle`: Cmd (or Ctrl) is held, which adds
    /// the shape under the pointer to the selection or takes it out.
    pub fn press_with(&mut self, x: f64, y: f64, shift: bool, toggle: bool, clicks: u32) -> bool {
        let pressed = self.press_inner(x, y, shift, toggle, clicks);
        self.prune_fresh_box(false);
        pressed
    }

    fn press_inner(&mut self, x: f64, y: f64, shift: bool, toggle: bool, clicks: u32) -> bool {
        self.drop_pending();
        if self.presenting {
            return self.show_step(true).is_some();
        }
        if let Some(done) = self.crop_press(x, y) {
            return done;
        }
        self.goal_x = None;
        if let Some(index) = self.thumb_at(x, y) {
            self.commit_preedit();
            // The keyboard goes to the thumbnails: nothing on the slide stays
            // selected.
            self.leave_text();
            self.selection = Selection::None;
            self.strip_focus = true;
            if toggle || shift {
                // Cmd/Ctrl adds or takes out a slide, Shift selects a range.
                let mode = if toggle {
                    deck::SlideSelect::Toggle
                } else {
                    deck::SlideSelect::Range
                };
                self.select_slide(index, mode);
                self.drag = None;
            } else {
                // A press on a slide of a group keeps the group (it may be
                // dragged); a click that does not move selects it alone.
                if !(self.slides_selected.len() > 1 && self.slides_selected.contains(&index)) {
                    self.select_slide(index, deck::SlideSelect::Only);
                }
                self.drag = Some(Drag::Slide {
                    from: index,
                    y,
                    moving: false,
                });
            }
            self.touch();
            return true;
        }
        if x < self.strip_width() {
            return false;
        }
        let was_strip = std::mem::replace(&mut self.strip_focus, false);
        let point = Point::new(x, y);
        if let Some(done) = self.rotate_press(point) {
            return done;
        }
        if let Some(done) = self.glue_press(point) {
            return done;
        }
        if let Some((shape, handle)) = self.handle_at(point) {
            let Some(found) = self.presentation.slides[self.current].shapes.get(shape) else {
                return false;
            };
            self.drag = Some(Drag::Resize {
                shape,
                handle,
                from: point,
                frame: found.frame,
                before: Box::new(self.presentation.slides[self.current].clone()),
            });
            return true;
        }
        if !toggle && let Some(done) = self.box_press(point) {
            return done;
        }
        self.snap.end();
        if let Some(done) = self.guide_press(point) {
            return done;
        }
        if let Some(done) = self.group_press(point, shift, toggle, was_strip, clicks) {
            return done;
        }
        // A press over a table cell goes to the table (caret, range, border)
        // unless it takes part in a selection of several shapes: Cmd/Ctrl or
        // Shift (when no cell of that table is selected), or one of the shapes
        // of the selection being dragged.
        let table = self.table_at(point);
        let multi_first = table.is_none_or(|t| {
            let in_table = matches!(&self.selection, Selection::Text { shape, cell: Some(_), .. }
                | Selection::Cells { shape, .. } if *shape == t);
            toggle
                || (shift && !in_table)
                || matches!(&self.selection, Selection::Shapes(list) if list.contains(&t))
        });
        if multi_first && let Some(done) = self.multi_press(point, shift, toggle, was_strip) {
            return done;
        }
        if let Some(done) = self.table_press(x, y, shift, clicks) {
            return done;
        }
        if !multi_first && let Some(done) = self.multi_press(point, shift, toggle, was_strip) {
            return done;
        }
        // In the text being typed into: the caret.
        if let Selection::Text {
            shape,
            cell: None,
            anchor,
            ..
        } = self.selection.clone()
            && self.inside_text(shape, point)
            && let Some(at) = self.text_at(shape, point)
        {
            self.commit_preedit();
            self.click_text(shape, at, shift.then_some(anchor), clicks);
            return true;
        }
        let Some(shape) = self.shape_at(point) else {
            let changed = self.selection != Selection::None || was_strip;
            self.leave_text();
            self.selection = Selection::None;
            self.drag = self.band_from(point);
            self.touch();
            return changed;
        };
        let takes_text = self.presentation.slides[self.current].shapes[shape].takes_text();
        if clicks >= 2 && takes_text {
            self.leave_text();
            let at = self.text_at(shape, point).unwrap_or_default();
            self.click_text(shape, at, None, clicks);
            return true;
        }
        let was_selected = self.selection.shape() == Some(shape);
        let text_at = if takes_text {
            self.text_at(shape, point)
        } else {
            None
        };
        self.leave_text();
        self.selection = Selection::Shape(shape);
        self.drag = Some(Drag::Pending {
            shape,
            from: point,
            was_selected,
            text_at,
        });
        self.touch();
        true
    }

    /// Whether a point is inside a shape's frame, away from its edge where
    /// a drag moves it.
    fn inside_text(&self, shape: usize, point: Point) -> bool {
        let Some(found) = self
            .presentation
            .slides
            .get(self.current)
            .and_then(|s| s.shapes.get(shape))
        else {
            return false;
        };
        let (rect, transform) = self.placed(found);
        let local = transform.inverse() * point;
        let edge = 4.0 * self.s();
        let inner = rect.inset(-edge);
        inner.width() > 0.0 && inner.height() > 0.0 && inner.contains(local)
    }

    fn click_text(&mut self, shape: usize, at: TextPos, extend: Option<TextPos>, clicks: u32) {
        let body = self.presentation.slides[self.current].shapes[shape]
            .text
            .clone()
            .unwrap_or_default();
        let (anchor, caret) = match clicks {
            2 => body.word_at(at),
            n if n >= 3 => (
                TextPos::new(at.para, 0),
                TextPos::new(
                    at.para,
                    body.paragraphs.get(at.para).map_or(0, Paragraph::len),
                ),
            ),
            _ => (extend.unwrap_or(at), at),
        };
        self.selection = Selection::Text {
            shape,
            cell: None,
            anchor,
            caret,
        };
        self.drag = Some(Drag::Text {
            shape,
            clicks,
            origin: (anchor, caret),
        });
        self.touch();
    }

    /// The pointer moved with the button down.
    pub fn drag(&mut self, x: f64, y: f64, shift: bool) -> bool {
        if let Some(done) = self.glue_drag(Point::new(x, y)) {
            return done;
        }
        let moved = self.drag_step(x, y, shift);
        self.settle_drag() || moved
    }

    fn drag_step(&mut self, x: f64, y: f64, shift: bool) -> bool {
        let point = Point::new(x, y);
        if let Some(done) = self.guide_drag_to(point) {
            return done;
        }
        let s = self.s();
        if let Some(done) = self.crop_drag(x, y, shift) {
            return done;
        }
        let Some(drag) = self.drag.clone() else {
            return false;
        };
        if let Some(done) = self.table_drag(&drag, point, shift) {
            return done;
        }
        match drag {
            Drag::Many { .. } | Drag::Band { .. } => self.multi_drag(drag, point, shift),
            Drag::Box { .. } => self.box_drag(drag, point, shift),
            // Followed by `glue_drag` before this is reached.
            Drag::Adjust { .. } | Drag::End { .. } => false,
            Drag::BoxRotate { group, .. } => self.box_rotate_drag(group, point, shift),
            Drag::Pending { shape, from, .. } => {
                if (point - from).hypot() <= CLICK_SLOP * s {
                    return false;
                }
                let slide = self.presentation.slides[self.current].clone();
                let frame = slide.shapes[shape].frame;
                self.drag = Some(Drag::Move {
                    shape,
                    from,
                    frame,
                    before: Box::new(slide),
                });
                self.drag(x, y, shift)
            }
            Drag::Move {
                shape, from, frame, ..
            } => {
                let (_, per) = self.page();
                let mut delta = (point - from) / per;
                if shift {
                    // Along one axis only.
                    if delta.x.abs() > delta.y.abs() {
                        delta.y = 0.0;
                    } else {
                        delta.x = 0.0;
                    }
                }
                let delta = self.snap_delta(&[(shape, frame)], &[], delta, shift);
                let moved = Frame {
                    x: frame.x + delta.x.round() as i64,
                    y: frame.y + delta.y.round() as i64,
                    ..frame
                };
                self.set_frame(shape, moved, None)
            }
            Drag::Resize {
                shape,
                handle,
                from,
                frame,
                before,
            } => {
                let (_, per) = self.page();
                let Some(found) = self.presentation.slides[self.current].shapes.get(shape) else {
                    return false;
                };
                // The pointer's movement in the shape's own (unrotated) axes.
                let (_, transform) = self.placed(found);
                let linear = Affine::new({
                    let c = transform.as_coeffs();
                    [c[0], c[1], c[2], c[3], 0.0, 0.0]
                });
                let delta = linear.inverse() * Point::new(point.x - from.x, point.y - from.y);
                let delta = Vec2::new(delta.x / per, delta.y / per);
                let line = found.geometry == Geometry::Line;
                let (rotation, flips) = (found.rotation, (found.flip_h, found.flip_v));
                // A picture whose ratio is locked keeps it unless Shift is
                // held (which then frees it); at its edges too.
                let locked = found.picture.as_ref().is_some_and(|p| p.lock_aspect);
                let keep = shift != locked;
                let resized = resize(frame, handle, delta, keep, line);
                let resized = self.snap_resize(shape, frame, handle, delta, keep, line, resized);
                let resized = if locked && !shift {
                    picture::proportional_edge(frame, resized, handle)
                } else {
                    resized
                };
                let resized = keep_anchor(frame, resized, handle, rotation, flips);
                // A table is scaled from the table the drag began with, not
                // from the last step, so that going small and back is exact.
                self.set_frame(shape, resized, Some(&before))
            }
            Drag::Rotate { shape, .. } => self.rotate_drag(shape, point, shift),
            Drag::Text {
                shape,
                clicks,
                origin,
            } => {
                let Some(at) = self.text_at(shape, point) else {
                    return false;
                };
                let body = self.presentation.slides[self.current].shapes[shape]
                    .text
                    .clone()
                    .unwrap_or_default();
                let (start, end) = origin;
                // After a double or triple click the drag goes by whole
                // words or paragraphs; inside the first one nothing moves.
                let unit = |at: TextPos| match clicks {
                    2 => body.word_at(at),
                    n if n >= 3 => (
                        TextPos::new(at.para, 0),
                        TextPos::new(
                            at.para,
                            body.paragraphs.get(at.para).map_or(0, Paragraph::len),
                        ),
                    ),
                    _ => (at, at),
                };
                let (new_anchor, new_caret) = if clicks < 2 {
                    (None, at)
                } else if at < start {
                    (Some(end), unit(at).0)
                } else if at > end {
                    (Some(start), unit(at).1)
                } else {
                    (Some(start), end)
                };
                if let Selection::Text { anchor, caret, .. } = &mut self.selection
                    && (*caret != new_caret || new_anchor.is_some_and(|a| *anchor != a))
                {
                    if let Some(a) = new_anchor {
                        *anchor = a;
                    }
                    *caret = new_caret;
                    self.touch();
                    return true;
                }
                false
            }
            Drag::Cells { .. } | Drag::Border { .. } => false,
            Drag::Slide { from, moving, .. } => {
                let start_y = match &self.drag {
                    Some(Drag::Slide { y: start, .. }) if !moving => *start,
                    _ => f64::NAN,
                };
                let moving = moving || (y - start_y).abs() > 4.0 * s;
                self.drag = Some(Drag::Slide {
                    from,
                    y: if moving { y } else { start_y },
                    moving,
                });
                self.touch();
                moving
            }
        }
    }

    /// Set a shape's frame while dragging, outside the history.
    fn set_frame(&mut self, shape: usize, frame: Frame, original: Option<&Slide>) -> bool {
        let index = self.current;
        let slide = &mut Arc::make_mut(&mut self.presentation).slides[index];
        let Some(found) = slide.shapes.get_mut(shape) else {
            return false;
        };
        if found.frame == frame {
            return false;
        }
        let from = found.frame;
        found.frame = frame;
        if let Some(table) = found.table.as_mut() {
            match original
                .and_then(|slide| slide.shapes.get(shape))
                .filter(|first| first.table.is_some())
            {
                Some(first) => {
                    *table = first.table.clone().unwrap_or_default();
                    tables::scale(table, first.frame, frame);
                }
                None => tables::scale(table, from, frame),
            }
        }
        // A body that shrinks its text on overflow follows the frame while
        // it is dragged (the release works it out again, with no change).
        if found.text.as_ref().is_some_and(|body| body.shrink) {
            body::shrink_to_fit(&mut self.shaper, found);
        }
        self.forget(Some(index));
        true
    }

    /// The button went up.
    pub fn release(&mut self) -> bool {
        if let Some(done) = self.crop_release() {
            return done;
        }
        if let Some(done) = self.guide_release() {
            return done;
        }
        let snapped = self.snap.end();
        let Some(drag) = self.drag.take() else {
            if snapped {
                self.touch();
            }
            return false;
        };
        // The connector whose end was dragged keeps its other glue.
        let keep = match &drag {
            Drag::End { shape, .. } => Some(*shape),
            _ => None,
        };
        if snapped {
            self.touch();
        }
        if let Some(done) = self.table_release(&drag) {
            return done;
        }
        match drag {
            Drag::Pending {
                shape,
                was_selected,
                text_at,
                ..
            } => {
                let Some(found) = self.presentation.slides[self.current].shapes.get(shape) else {
                    return false;
                };
                // A click on text puts the caret there: at once on text
                // boxes and placeholders, on other shapes once selected.
                let texty = found.takes_text()
                    && (was_selected
                        || found.placeholder.is_some()
                        || found.fill.is_none() && found.line.is_none());
                match text_at {
                    Some(at) if texty => {
                        self.selection = Selection::Text {
                            shape,
                            cell: None,
                            anchor: at,
                            caret: at,
                        };
                        self.touch();
                        true
                    }
                    _ => false,
                }
            }
            Drag::Move { before, .. }
            | Drag::Resize { before, .. }
            | Drag::Rotate { before, .. }
            | Drag::Adjust { before, .. }
            | Drag::End { before, .. }
            | Drag::Box { before, .. }
            | Drag::BoxRotate { before, .. } => {
                let index = self.current;
                // A body that shrinks its text on overflow is fitted to the
                // new frame.
                self.fit_changed(index, &before);
                self.settle_release(&before, keep);
                // A table's rows grew to their text (and the frame with
                // them) while it was resized.
                if let Some(shape) = self.selection.shape()
                    && self.is_table(shape)
                {
                    self.grow_table(index, shape);
                }
                let after = self.presentation.slides[index].clone();
                if after == *before {
                    return false;
                }
                let selection = self.selection.clone();
                self.push(Step {
                    change: Change::Slide(index, before, Box::new(after)),
                    before: (index, selection.clone()),
                    after: (index, selection),
                    typing: None,
                });
                true
            }
            Drag::Text { .. } | Drag::Cells { .. } | Drag::Border { .. } => false,
            Drag::Many { .. } | Drag::Band { .. } => self.multi_release(drag),
            Drag::Slide { from, y, moving } => {
                self.touch();
                if moving {
                    let slot = self.drop_slot(y);
                    if self.slides_selected.len() > 1 && self.slides_selected.contains(&from) {
                        return self.move_selected_slides(slot);
                    }
                    let to = if slot > from { slot - 1 } else { slot };
                    return self.move_slide(from, to);
                }
                // A click on a slide of a group: it alone.
                if self.slides_selected.len() > 1 {
                    self.select_slide(from, deck::SlideSelect::Only);
                }
                true
            }
        }
    }

    /// Where a dragged slide would go, while one is dragged.
    pub(super) fn drop_indicator(&self) -> Option<usize> {
        match &self.drag {
            Some(Drag::Slide {
                y, moving: true, ..
            }) => Some(self.drop_slot(*y)),
            _ => None,
        }
    }

    /// The pointer's look over a point.
    pub fn cursor_at(&self, x: f64, y: f64) -> Cursor {
        if self.presenting || x < self.strip_width() {
            return Cursor::Default;
        }
        let point = Point::new(x, y);
        if let Some(cursor) = self.crop_cursor_at(point) {
            return cursor;
        }
        if let Some(cursor) = self.rotation_cursor(point) {
            return cursor;
        }
        if let Some(cursor) = self.box_cursor(point) {
            return cursor;
        }
        if let Some(cursor) = self.glue_cursor(point) {
            return cursor;
        }
        if let Some((shape, handle)) = self.handle_at(point) {
            return match self.presentation.slides[self.current].shapes.get(shape) {
                Some(found) => {
                    groups::handle_cursor(handle, found.rotation, (found.flip_h, found.flip_v))
                }
                None => handle.cursor(),
            };
        }
        if let Some(cursor) = self.guide_cursor(point) {
            return cursor;
        }
        if let Some(cursor) = self.table_cursor(x, y) {
            return cursor;
        }
        if let Selection::Text {
            shape, cell: None, ..
        } = self.selection
            && self.inside_text(shape, point)
        {
            return Cursor::Text;
        }
        match self.shape_at(point) {
            Some(shape) => {
                let found = &self.presentation.slides[self.current].shapes[shape];
                let texty = found.takes_text()
                    && (found.placeholder.is_some()
                        || found.fill.is_none() && found.line.is_none());
                if texty { Cursor::Text } else { Cursor::Move }
            }
            None => Cursor::Default,
        }
    }

    // --- Typing ---

    /// Type text: into the text with the caret, or in place of a selected
    /// shape's text. Returns whether anything changed.
    pub fn type_text(&mut self, text: &str) -> bool {
        if text.is_empty() {
            return false;
        }
        if !self.begin_typing() {
            return false;
        }
        let Selection::Text { shape, cell, .. } = self.selection else {
            return false;
        };
        let ends_a_word = text.ends_with(char::is_whitespace);
        let text = text.to_owned();
        let pending = self.take_pending();
        self.goal_x = None;
        let changed = self.edit(
            Some(tables::typing_key(shape, cell)),
            move |slide, selection, _| {
                let Selection::Text { anchor, caret, .. } = selection.clone() else {
                    return false;
                };
                let Some(body) = tables::text_of_mut(slide, shape, cell) else {
                    return false;
                };
                let from = body.delete(anchor, caret);
                let at = body.insert(from, &text);
                if let Some(run) = &pending {
                    pending::restyle(body, from, at, run);
                }
                *selection = Selection::Text {
                    shape,
                    cell,
                    anchor: at,
                    caret: at,
                };
                true
            },
        );
        if changed && ends_a_word {
            // A web address before a space becomes a link, in a step of its
            // own.
            self.auto_link();
        }
        changed
    }

    /// With a shape selected, typing replaces its text: select all of it.
    fn begin_typing(&mut self) -> bool {
        match self.selection {
            Selection::Text { .. } => true,
            Selection::Cells { .. } => self.begin_typing_in_cells(),
            Selection::Shape(shape) if self.is_table(shape) => self.begin_typing_in_cells(),
            Selection::Shape(shape) => {
                let index = self.current;
                let Some(found) = self.presentation.slides[index].shapes.get(shape) else {
                    return false;
                };
                if !found.takes_text() {
                    return false;
                }
                if found.text.is_none() {
                    // A shape without text gets a body as PowerPoint's shapes
                    // have: centred, in the shape's text colour.
                    let look = self.presentation.slides[index].look.clone();
                    let slide = &mut Arc::make_mut(&mut self.presentation).slides[index];
                    slide.shapes[shape].text = Some(shape_body(&look, false));
                }
                let body = self.presentation.slides[index].shapes[shape]
                    .text
                    .clone()
                    .unwrap_or_default();
                self.selection = Selection::Text {
                    shape,
                    cell: None,
                    anchor: TextPos::default(),
                    caret: body.end(),
                };
                true
            }
            Selection::None | Selection::Shapes(_) | Selection::Objects { .. } => false,
        }
    }

    /// An input method's event. Returns whether anything shown changed.
    pub fn ime(&mut self, event: ImeEvent) -> bool {
        match event {
            ImeEvent::Preedit { text, cursor } => {
                if text.is_empty() {
                    return self.preedit.take().is_some() && {
                        self.touch();
                        true
                    };
                }
                if self.preedit.is_none() {
                    if !self.begin_typing() {
                        return false;
                    }
                    // A selection goes when the composition starts.
                    if let Selection::Text {
                        shape,
                        cell,
                        anchor,
                        caret,
                    } = self.selection.clone()
                        && anchor != caret
                    {
                        self.edit(
                            Some(tables::typing_key(shape, cell)),
                            |slide, selection, _| {
                                let Some(body) = tables::text_of_mut(slide, shape, cell) else {
                                    return false;
                                };
                                let at = body.delete(anchor, caret);
                                *selection = Selection::Text {
                                    shape,
                                    cell,
                                    anchor: at,
                                    caret: at,
                                };
                                true
                            },
                        );
                    }
                }
                if !self.is_editing_text() {
                    return false;
                }
                self.preedit = Some((text, cursor));
                self.touch();
                true
            }
            ImeEvent::Commit(text) => {
                self.preedit = None;
                self.touch();
                self.type_text(&text) || true
            }
            ImeEvent::Enabled => false,
            ImeEvent::Disabled => {
                let had = self.preedit.take().is_some();
                if had {
                    self.touch();
                }
                had
            }
        }
    }

    /// A composition left open is committed as it stands.
    pub(super) fn commit_preedit(&mut self) {
        if let Some((text, _)) = self.preedit.take() {
            self.type_text(&text);
        }
    }

    /// Leave the text being typed into; the shape stays selected.
    pub(super) fn leave_text(&mut self) {
        self.commit_preedit();
        if let Selection::Text { shape, .. } | Selection::Cells { shape, .. } = self.selection {
            self.selection = Selection::Shape(shape);
            self.touch();
        }
    }

    /// Backspace (`forward` false) or Delete: the selected text, the
    /// character before or after the caret, the selected shape, or with the
    /// thumbnails in focus the current slide.
    pub fn delete(&mut self, forward: bool) -> bool {
        if self.strip_focus {
            return self.delete_slide();
        }
        match self.selection.clone() {
            Selection::Cells { .. } => self.clear_cells(),
            Selection::Text {
                shape,
                cell,
                anchor,
                caret,
            } => {
                self.goal_x = None;
                self.edit(None, move |slide, selection, _| {
                    let Some(body) = tables::text_of_mut(slide, shape, cell) else {
                        return false;
                    };
                    let (from, to) = if anchor != caret {
                        (anchor, caret)
                    } else if forward {
                        match body.after(caret) {
                            Some(next) => (caret, next),
                            None => return false,
                        }
                    } else {
                        match body.before(caret) {
                            Some(previous) => (previous, caret),
                            // Backspace at the start of a list item takes
                            // its bullet away first.
                            None => {
                                let first = body.paragraphs.first_mut();
                                return match first {
                                    Some(p) if p.list.is_some() => {
                                        p.list = None;
                                        body.renumber();
                                        true
                                    }
                                    _ => false,
                                };
                            }
                        }
                    };
                    let at = body.delete(from, to);
                    *selection = Selection::Text {
                        shape,
                        cell,
                        anchor: at,
                        caret: at,
                    };
                    true
                })
            }
            Selection::Shape(_) | Selection::Shapes(_) | Selection::Objects { .. } => {
                self.delete_shape()
            }
            Selection::None => false,
        }
    }

    /// Enter: a new paragraph; with `line_break`, a new line in this one.
    pub fn enter(&mut self, line_break: bool) -> bool {
        if self.cropping.is_some() {
            return self.end_crop(true);
        }
        let Selection::Text {
            shape,
            cell,
            anchor,
            caret,
        } = self.selection.clone()
        else {
            return self.begin_typing() && {
                self.touch();
                true
            };
        };
        self.goal_x = None;
        let changed = self.edit(None, move |slide, selection, _| {
            let Some(body) = tables::text_of_mut(slide, shape, cell) else {
                return false;
            };
            let at = body.delete(anchor, caret);
            let at = if line_break {
                body.insert(at, &LINE_BREAK.to_string())
            } else {
                body.split(at)
            };
            *selection = Selection::Text {
                shape,
                cell,
                anchor: at,
                caret: at,
            };
            true
        });
        if changed && !line_break {
            self.auto_link();
        }
        changed
    }

    /// Tab: at the start of a paragraph, or over several, one level deeper
    /// (shallower with Shift); elsewhere a tab character.
    pub fn tab(&mut self, shift: bool) -> bool {
        if let Some(done) = self.table_tab(shift) {
            return done;
        }
        let Selection::Text { anchor, caret, .. } = self.selection else {
            return false;
        };
        if anchor.para != caret.para || caret.offset == 0 || shift {
            return self.format(TextFormat::Indent(!shift));
        }
        self.type_text("\t")
    }

    /// Esc: out of the text, then nothing selected.
    pub fn escape(&mut self) -> bool {
        if self.cropping.is_some() {
            return self.end_crop(false);
        }
        if self.cancel_glue_drag() || self.cancel_drag() {
            return true;
        }
        self.strip_focus = false;
        match self.selection {
            Selection::Text { .. } | Selection::Cells { .. } => {
                self.preedit = None;
                self.leave_text();
                true
            }
            Selection::Shape(_) | Selection::Shapes(_) | Selection::Objects { .. } => {
                // A shape in a group: the group; then nothing.
                if !self.select_parent() {
                    self.selection = Selection::None;
                }
                self.prune_fresh_box(false);
                self.touch();
                true
            }
            Selection::None => false,
        }
    }

    /// Select all of the text being typed into.
    pub fn select_all(&mut self) -> bool {
        if self.strip_focus {
            return self.select_all_slides();
        }
        let Selection::Text { shape, cell, .. } = self.selection else {
            return self.select_all_cells() || self.select_all_shapes();
        };
        let Some(body) = self.body(shape) else {
            return false;
        };
        let end = body.end();
        self.selection = Selection::Text {
            shape,
            cell,
            anchor: TextPos::default(),
            caret: end,
        };
        self.touch();
        true
    }

    /// The text of the shape being edited, or of the table cell the caret
    /// is in.
    fn body(&self, shape: usize) -> Option<&TextBody> {
        let cell = match self.selection {
            Selection::Text { cell, .. } => cell,
            _ => None,
        };
        tables::text_of(
            self.presentation
                .slides
                .get(self.current)?
                .shapes
                .get(shape)?,
            cell,
        )
    }

    /// Move the caret; with `extend` the selection grows. `word` moves by
    /// words left and right.
    pub fn move_caret(&mut self, direction: CaretMove, extend: bool) -> bool {
        self.drop_pending();
        if let Some(done) = self.table_arrow(direction, extend) {
            return done;
        }
        let Selection::Text {
            shape,
            cell,
            anchor,
            caret,
        } = self.selection.clone()
        else {
            return false;
        };
        let Some(body) = self.body(shape).cloned() else {
            return false;
        };
        // Text that runs down the page: the arrow keys follow the screen.
        let direction = Self::arrow_for_screen(self.text_direction_of(shape, cell), direction);
        let (start, end) = (anchor.min(caret), anchor.max(caret));
        let mut vertical = false;
        let to = match direction {
            CaretMove::Left if !extend && anchor != caret => start,
            CaretMove::Right if !extend && anchor != caret => end,
            CaretMove::Left => body.before(caret).unwrap_or(caret),
            CaretMove::Right => body.after(caret).unwrap_or(caret),
            CaretMove::WordLeft => {
                // Back over spaces, then to the start of the word before.
                let mut at = caret;
                while let Some(previous) = body.before(at) {
                    if previous.para != at.para {
                        if at == caret {
                            at = previous;
                        }
                        break;
                    }
                    let gap = body.text_in(previous, at);
                    if !gap.chars().all(|c| c == ' ' || c == '\t') {
                        break;
                    }
                    at = previous;
                }
                match body.before(at) {
                    Some(previous) if previous.para == at.para => body.word_at(previous).0,
                    _ => at,
                }
            }
            CaretMove::WordRight => {
                let (_, word_end) = body.word_at(caret);
                let mut at = if word_end > caret {
                    word_end
                } else {
                    body.after(caret).unwrap_or(caret)
                };
                // And the spaces after it.
                while let Some(next) = body.after(at) {
                    if next.para != at.para
                        || !body
                            .text_in(at, next)
                            .chars()
                            .all(|c| c == ' ' || c == '\t')
                    {
                        break;
                    }
                    at = next;
                }
                at
            }
            CaretMove::Up | CaretMove::Down => {
                vertical = true;
                match self.vertical(shape, cell, caret, direction == CaretMove::Down) {
                    Some(at) => at,
                    None if direction == CaretMove::Up => TextPos::default(),
                    None => body.end(),
                }
            }
            CaretMove::LineStart | CaretMove::LineEnd => self
                .line_edge(shape, cell, caret, direction == CaretMove::LineEnd)
                .unwrap_or(caret),
            CaretMove::Start => TextPos::default(),
            CaretMove::End => body.end(),
        };
        if !vertical {
            self.goal_x = None;
        }
        let selection = Selection::Text {
            shape,
            cell,
            anchor: if extend { anchor } else { to },
            caret: to,
        };
        if selection == self.selection {
            return false;
        }
        self.selection = selection;
        self.touch();
        true
    }

    /// The position a line up or down from `caret`, keeping to the same x.
    pub(super) fn vertical(
        &mut self,
        shape: usize,
        cell: Option<(usize, usize)>,
        caret: TextPos,
        down: bool,
    ) -> Option<TextPos> {
        let laid = self.text_layout(shape, cell)?;
        // Lines go on from piece to piece (paragraph to paragraph, column
        // to column) in the order of the text.
        let at = text_space::piece_of(&laid.paras, caret.para, caret.offset)?;
        let para = laid.paras.get(at)?;
        let (x, y, h) = Self::caret_box(para, caret.offset);
        // The goal is the distance along the line from the column's left.
        let goal = *self.goal_x.get_or_insert(x - para.col_x);
        let target_y = if down { y + h * 1.5 } else { y - h * 0.5 };
        let (index, target) = if down {
            if target_y < para.y + para.height {
                (at, para)
            } else {
                let next = at + 1;
                (next, laid.paras.get(next)?)
            }
        } else if target_y >= para.y {
            (at, para)
        } else {
            let previous = at.checked_sub(1)?;
            (previous, laid.paras.get(previous)?)
        };
        let local_y = if index == at {
            target_y - target.y
        } else if down {
            1.0
        } else {
            target.height - 1.0
        };
        let offset = match &target.laid {
            Some(paragraph) => {
                paragraph.offset_at((goal + target.col_x - target.x) as f32, local_y as f32)
            }
            None => 0,
        };
        Some(TextPos::new(target.index, offset))
    }

    /// The start or end of the line the caret is on.
    fn line_edge(
        &mut self,
        shape: usize,
        cell: Option<(usize, usize)>,
        caret: TextPos,
        end: bool,
    ) -> Option<TextPos> {
        let laid = self.text_layout(shape, cell)?;
        let para = laid
            .paras
            .get(text_space::piece_of(&laid.paras, caret.para, caret.offset)?)?;
        let Some(paragraph) = &para.laid else {
            return Some(TextPos::new(caret.para, 0));
        };
        let ranges = paragraph.line_ranges();
        let range = ranges
            .iter()
            .find(|r| caret.offset >= r.start && caret.offset <= r.end)
            .or(ranges.last())?;
        Some(TextPos::new(
            caret.para,
            if end { range.end } else { range.start },
        ))
    }

    /// The selected text; with `cut` it is deleted.
    pub fn copy(&mut self, cut: bool) -> Option<String> {
        let Selection::Text {
            anchor,
            caret,
            shape,
            ..
        } = self.selection
        else {
            return None;
        };
        if anchor == caret {
            return None;
        }
        let text = self.body(shape)?.text_in(anchor, caret);
        if cut {
            self.delete(false);
        }
        Some(text)
    }

    pub fn paste(&mut self, text: &str) -> bool {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        // Text with tabs (or lines, over cells) goes one field to a cell.
        if let Some(done) = self.paste_into_cells(&text) {
            return done;
        }
        // Text pasted into the text box just made for it is one step with
        // the box.
        let joined_at = self.fresh_box_to_fill();
        let done = self.type_text(&text);
        if let (true, Some(depth)) = (done, joined_at) {
            self.join_fresh_box_steps(depth);
        }
        done
    }

    // --- Formatting ---

    /// What the toolbar acts on: the selected text, or all of a selected
    /// shape's.
    fn format_range(&self) -> Option<(usize, TextPos, TextPos)> {
        match self.selection {
            Selection::Text {
                shape,
                anchor,
                caret,
                ..
            } => Some((shape, anchor.min(caret), anchor.max(caret))),
            Selection::Shape(shape) => {
                let body = self.body(shape)?;
                Some((shape, TextPos::default(), body.end()))
            }
            Selection::Cells { .. }
            | Selection::None
            | Selection::Shapes(_)
            | Selection::Objects { .. } => None,
        }
    }

    /// How the text the toolbar acts on looks; `None` when there is none.
    pub fn look(&self) -> Option<TextLook> {
        if let Some(look) = self.cells_look() {
            return look;
        }
        if let Selection::Shapes(list) | Selection::Objects { shapes: list, .. } = &self.selection {
            return self.shapes_look(list);
        }
        if let Some(look) = self.pending_look() {
            return look;
        }
        let (shape, start, end) = self.format_range()?;
        let body = self.body(shape)?;
        look_of_range(body, start, end)
    }

    /// Apply a format to the text the toolbar acts on.
    pub fn format(&mut self, format: TextFormat) -> bool {
        self.commit_preedit();
        if let Selection::Shapes(list) | Selection::Objects { shapes: list, .. } =
            self.selection.clone()
        {
            return self.format_shapes(&list, &format);
        }
        if let Some(done) = self.format_cells(&format) {
            return done;
        }
        if let Some(done) = self.format_pending(&format) {
            return done;
        }
        let Some((shape, start, end)) = self.format_range() else {
            return false;
        };
        let Some(look) = self.look() else {
            return false;
        };
        let cell = match self.selection {
            Selection::Text { cell, .. } => cell,
            _ => None,
        };
        self.edit(None, move |slide, _, _| {
            let Some(body) = tables::text_of_mut(slide, shape, cell) else {
                return false;
            };
            apply_text_format(body, start, end, &format, &look)
        })
    }

    // --- Shapes ---

    /// Insert a shape in the middle of the slide and select it; a text box
    /// gets the caret.
    pub fn insert_shape(&mut self, kind: NewShape) -> bool {
        self.commit_preedit();
        if self.count() == 0 {
            return false;
        }
        if let NewShape::Preset(name) = kind
            && !aster_shapes::is_preset(name)
        {
            return false;
        }
        // A new shape leaves the box before it.
        self.prune_fresh_box(true);
        let made = self.edit(None, |slide, selection, (w, h)| {
            let look = slide.look.clone();
            let (width, height) = match kind {
                NewShape::TextBox => (4.0 * INCH, 0.5 * INCH),
                NewShape::Line | NewShape::Arrow => (3.0 * INCH, 0.0),
                NewShape::Preset(name) if aster_shapes::is_connector(name) => (2.0 * INCH, INCH),
                _ => (2.0 * INCH, 1.5 * INCH),
            };
            let (width, height) = (width as i64, height as i64);
            let frame = Frame::new((w - width) / 2, (h - height) / 2, width, height);
            let frame = place::free_frame(slide, frame, (w, h));
            let geometry = match kind {
                NewShape::TextBox | NewShape::Rect => Geometry::Rect,
                NewShape::RoundRect => Geometry::RoundRect,
                NewShape::Ellipse => Geometry::Ellipse,
                NewShape::Line | NewShape::Arrow => Geometry::Line,
                NewShape::Triangle => Geometry::Other("triangle".to_owned()),
                NewShape::RightArrow => Geometry::Other("rightArrow".to_owned()),
                NewShape::Preset("straightConnector1" | "line") => Geometry::Line,
                NewShape::Preset("rect") => Geometry::Rect,
                NewShape::Preset("roundRect") => Geometry::RoundRect,
                NewShape::Preset("ellipse") => Geometry::Ellipse,
                NewShape::Preset(name) => Geometry::Other(name.to_owned()),
            };
            let mut shape = Shape::new(frame, geometry, Role::Shape);
            match kind {
                NewShape::TextBox => {
                    let mut body = TextBody {
                        grow: true,
                        levels: Some(look.text.clone()),
                        ..TextBody::default()
                    };
                    body.ensure_paragraph();
                    shape.text = Some(body);
                }
                NewShape::Line | NewShape::Arrow => {
                    let mut line = Outline::new(look.accent, 12_700);
                    if kind == NewShape::Arrow {
                        line.tail = Some(Arrow {
                            kind: ArrowKind::Triangle,
                            width: ArrowSize::Medium,
                            length: ArrowSize::Medium,
                        });
                    }
                    shape.line = Some(line);
                }
                NewShape::Preset(name) if aster_shapes::is_connector(name) => {
                    shape.line = Some(Outline::new(look.accent, 12_700));
                }
                _ => {
                    shape.fill = Some(Fill::Solid(look.accent));
                    shape.line = Some(Outline::new(look.accent_line, 12_700));
                    shape.text = Some(shape_body(&look, true));
                }
            }
            slide.shapes.push(shape);
            let index = slide.shapes.len() - 1;
            *selection = match kind {
                NewShape::TextBox => Selection::Text {
                    shape: index,
                    cell: None,
                    anchor: TextPos::default(),
                    caret: TextPos::default(),
                },
                _ => Selection::Shape(index),
            };
            true
        });
        if made && kind == NewShape::TextBox {
            self.note_fresh_box();
        }
        made
    }

    /// Insert a picture (PNG or JPEG bytes, `pixels` its size) in the middle
    /// of the slide, at most two thirds of it.
    pub fn insert_picture(&mut self, image: Arc<[u8]>, pixels: (u32, u32)) -> bool {
        self.commit_preedit();
        if self.count() == 0 {
            return false;
        }
        self.edit(None, |slide, selection, (w, h)| {
            // 96 pixels an inch.
            let (mut width, mut height) = (
                f64::from(pixels.0.max(1)) * 9_525.0,
                f64::from(pixels.1.max(1)) * 9_525.0,
            );
            let fit = (w as f64 * 2.0 / 3.0 / width)
                .min(h as f64 * 2.0 / 3.0 / height)
                .min(1.0);
            width *= fit;
            height *= fit;
            let (width, height) = (width.round() as i64, height.round() as i64);
            let frame = Frame::new((w - width) / 2, (h - height) / 2, width, height);
            let frame = place::free_frame(slide, frame, (w, h));
            let mut shape = Shape::new(frame, Geometry::Rect, Role::Picture);
            shape.picture = Some(Picture::new(image));
            slide.shapes.push(shape);
            *selection = Selection::Shape(slide.shapes.len() - 1);
            true
        })
    }

    /// Delete the selected shape, or all the selected shapes.
    pub fn delete_shape(&mut self) -> bool {
        let shapes = self.selection.shapes();
        if shapes.is_empty() {
            return false;
        }
        self.preedit = None;
        self.edit(None, |slide, selection, _| {
            let mut changed = false;
            for &shape in shapes.iter().rev() {
                if shape >= slide.shapes.len() || slide.shapes[shape].inherited {
                    continue;
                }
                slide.shapes.remove(shape);
                changed = true;
            }
            if changed {
                slide.tidy_groups();
                *selection = Selection::None;
            }
            changed
        })
    }

    /// A copy of the selected shape, or of each selected shape, a little
    /// down and to the right; the copies are selected.
    pub fn duplicate_shape(&mut self) -> bool {
        self.commit_preedit();
        let shapes = self.selection.shapes();
        if shapes.is_empty() {
            return false;
        }
        if self.in_groups() {
            return self.duplicate_objects_selected();
        }
        self.edit(None, |slide, selection, _| {
            let mut made = Vec::new();
            for &shape in &shapes {
                let Some(found) = slide.shapes.get(shape) else {
                    continue;
                };
                let mut copy = found.clone();
                copy.frame.x += 228_600;
                copy.frame.y += 228_600;
                copy.anim_id = 0;
                if let Some(source) = &mut copy.source {
                    source.copy = true;
                }
                made.push((shape, copy));
            }
            if made.is_empty() {
                return false;
            }
            let first = slide.shapes.len();
            let originals: Vec<usize> = made.iter().map(|m| m.0).collect();
            slide.shapes.extend(made.into_iter().map(|m| m.1));
            slide.renumber_copies(first);
            // The copies play with the originals.
            for (n, original) in originals.into_iter().enumerate() {
                slide.copy_effects(original, first + n, aster_ooxml::animate::retarget);
            }
            *selection = Selection::of((first..slide.shapes.len()).collect());
            true
        })
    }

    /// Bring the selected shape (or shapes, in the order they have) in
    /// front of all others, or behind them all (still in front of the
    /// layout's and master's).
    pub fn order_shape(&mut self, front: bool) -> bool {
        self.commit_preedit();
        let shapes = self.selection.shapes();
        if shapes.is_empty() {
            return false;
        }
        if self.in_groups() {
            return self.order(if front {
                aster_slides::Order::Front
            } else {
                aster_slides::Order::Back
            });
        }
        self.edit(None, |slide, selection, _| {
            let shapes: Vec<usize> = shapes
                .iter()
                .copied()
                .filter(|&i| i < slide.shapes.len())
                .collect();
            if shapes.is_empty() {
                return false;
            }
            let count = slide.shapes.len();
            let behind = slide.shapes.iter().take_while(|s| s.inherited).count();
            // Where they are afterwards: the end, or just after what is
            // inherited.
            let wanted: Vec<usize> = if front {
                (count - shapes.len()..count).collect()
            } else {
                (behind..behind + shapes.len()).collect()
            };
            if wanted == shapes {
                return false;
            }
            let mut moved = Vec::with_capacity(shapes.len());
            for &i in shapes.iter().rev() {
                moved.push(slide.shapes.remove(i));
            }
            moved.reverse();
            let at = if front { slide.shapes.len() } else { behind };
            for (k, shape) in moved.into_iter().enumerate() {
                slide.shapes.insert(at + k, shape);
            }
            *selection = match selection.clone() {
                Selection::Text {
                    cell,
                    anchor,
                    caret,
                    ..
                } => Selection::Text {
                    shape: wanted[0],
                    cell,
                    anchor,
                    caret,
                },
                _ => Selection::of(wanted),
            };
            true
        })
    }

    /// Move the selected shape, or all the selected shapes, by EMU, or with
    /// nothing selected change nothing.
    pub fn nudge(&mut self, dx: i64, dy: i64) -> bool {
        if matches!(self.selection, Selection::Objects { .. }) {
            return self.nudge_objects(dx, dy);
        }
        let shapes = match &self.selection {
            Selection::Shape(_) | Selection::Shapes(_) => self.selection.shapes(),
            _ => return false,
        };
        self.edit(None, |slide, _, _| {
            let mut changed = false;
            for shape in shapes {
                if let Some(found) = slide.shapes.get_mut(shape) {
                    found.frame.x += dx;
                    found.frame.y += dy;
                    changed = true;
                }
            }
            changed
        })
    }

    // --- Slides ---

    /// A new slide on layout `layout` after the current one.
    pub fn add_slide(&mut self, layout: usize) -> bool {
        let template = self
            .presentation
            .layouts
            .get(layout)
            .map(|l| l.slide.clone());
        let fallback = self
            .presentation
            .slides
            .get(self.current)
            .map(|s| s.look.clone())
            .unwrap_or_default();
        self.edit_deck(|slides, current| {
            let slide = template.unwrap_or_else(|| Slide {
                look: fallback,
                ..Slide::default()
            });
            let at = if slides.is_empty() { 0 } else { *current + 1 };
            slides.insert(at, slide);
            *current = at;
            true
        })
    }

    /// A copy of the current slide after it (of each selected slide, as a
    /// block after the last of them, when several are selected).
    pub fn duplicate_slide(&mut self) -> bool {
        self.duplicate_slides()
    }

    /// Delete the current slide (every selected slide).
    pub fn delete_slide(&mut self) -> bool {
        self.delete_slides()
    }

    /// Move slide `from` to be slide `to`.
    pub fn move_slide(&mut self, from: usize, to: usize) -> bool {
        if from == to {
            return false;
        }
        self.edit_deck(|slides, current| {
            if from >= slides.len() || to >= slides.len() {
                return false;
            }
            let slide = slides.remove(from);
            slides.insert(to, slide);
            *current = to;
            true
        })
    }

    /// Give the current slide these speaker notes; typing on joins one step.
    pub fn set_notes(&mut self, notes: &str) -> bool {
        let notes = (!notes.trim().is_empty()).then(|| notes.to_owned());
        if self.presentation.slides.get(self.current).map(|s| &s.notes) == Some(&notes) {
            return false;
        }
        self.edit(Some(usize::MAX), |slide, _, _| {
            slide.notes = notes;
            true
        })
    }

    // --- Slide show ---

    pub fn is_presenting(&self) -> bool {
        self.presenting
    }

    /// Start the show at the current slide.
    pub fn start_show(&mut self) {
        self.commit_preedit();
        self.presenting = true;
        self.drag = None;
        self.begin_show();
        self.touch();
    }

    pub fn end_show(&mut self) {
        self.presenting = false;
        self.finish_show();
        self.touch();
    }

    // --- Drawing ---

    /// The shape being typed into, laid out with its composition.
    pub(super) fn edited_layout(&mut self, _page: Rect) -> Option<LaidShape> {
        let Selection::Text { shape, cell, .. } = self.selection else {
            return None;
        };
        match cell {
            Some(at) => self.edited_table_layout(shape, at),
            None => self.text_layout(shape, None),
        }
    }

    /// The dotted frame and the prompt of an empty placeholder, drawn by
    /// `draw_slide` at the placeholder's place in the stacking order, so
    /// that shapes above it cover them. Not while the text is typed into
    /// (then only the frame).
    pub(super) fn draw_prompt(&mut self, i: usize, page: Rect) {
        let s = self.s();
        let presentation = self.presentation.clone();
        let Some(shape) = presentation
            .slides
            .get(self.current)
            .and_then(|slide| slide.shapes.get(i))
        else {
            return;
        };
        let per = page.width() / presentation.size.0.max(1) as f64;
        let editing = match self.selection {
            Selection::Text {
                shape, cell: None, ..
            } => Some(shape),
            _ => None,
        };
        let Some(placeholder) = &shape.placeholder else {
            return;
        };
        if shape.inherited || !shape.text.as_ref().is_some_and(TextBody::is_empty) {
            return;
        }
        let rect = Self::frame_rect(&shape.frame, page, per);
        let transform = shape_transform(shape, rect);
        self.ctx.set_transform(transform);
        self.ctx.set_paint(color(self.style.secondary));
        self.ctx
            .set_stroke(Stroke::new(s.max(1.0)).with_dashes(0.0, [3.0 * s, 3.0 * s]));
        self.ctx.stroke_path(&rect.to_path(0.1));
        self.ctx.set_transform(Affine::IDENTITY);
        if editing == Some(i) {
            return;
        }
        let prompt = match placeholder.kind.as_str() {
            "title" | "ctrTitle" => self.style.prompt_title.clone(),
            "subTitle" => self.style.prompt_subtitle.clone(),
            _ => self.style.prompt_text.clone(),
        };
        let body = shape.text.as_ref().expect("checked above");
        let paragraph = body.paragraphs.first();
        let size = paragraph.map_or(18.0, |p| p.end.size);
        let size = (f64::from(size) * aster_slides::EMU_PER_POINT * per / s) as f32;
        let align = match paragraph.map(|p| p.align) {
            Some(SlideAlign::Center) => Align::Center,
            Some(SlideAlign::Right) => Align::End,
            _ => Align::Start,
        };
        let mut laid = simple(
            &mut self.shaper,
            &prompt,
            size.max(1.0),
            [0x80, 0x80, 0x80, 0xff],
            self.scale,
            align,
        );
        let [left, top, right, bottom] = body.insets.map(|v| v as f64 * per);
        let room = (rect.width() - left - right).max(1.0);
        if f64::from(laid.width()) > room {
            laid = self.shaper.lay_out(&aster_text::Spec {
                text: &prompt,
                base: aster_text::Style {
                    family: aster_text::Family::SystemUi,
                    size: size.max(1.0),
                    color: [0x80, 0x80, 0x80, 0xff],
                    bold: false,
                    italic: false,
                    underline: false,
                    strike: false,
                    rise: 0.0,
                },
                spans: &[],
                language: aster_text::segment::guess_language(
                    &prompt,
                    crate::text_surface::DEFAULT_LANGUAGE,
                ),
                width: Some(room as f32),
                scale: self.scale,
                line_height: 1.2,
                align,
                rules: aster_text::Rules::for_language("en"),
            });
        }
        let height = f64::from(laid.height());
        let y = match body.anchor {
            Anchor::Top => rect.y0 + top,
            Anchor::Middle => rect.y0 + top + (rect.height() - top - bottom - height) / 2.0,
            Anchor::Bottom => rect.y1 - bottom - height,
        };
        let x = match align {
            Align::Start => rect.x0 + left,
            Align::Center => rect.x0 + left + (room - f64::from(laid.width())) / 2.0,
            Align::End => rect.x1 - right - f64::from(laid.width()),
        };
        self.ctx
            .set_transform(transform * Affine::translate((x, y)));
        super::draw_text(
            &mut self.ctx,
            &mut self.resources,
            &laid,
            f32::MIN,
            f32::MAX,
            self.scale,
            &mut self.glyphs,
        );
        self.ctx.set_transform(Affine::IDENTITY);
    }

    /// The selection's frame and handles, selected text and the caret (the
    /// prompts of empty placeholders are drawn with the slide).
    pub(super) fn draw_editing(&mut self, page: Rect) {
        let s = self.s();
        let presentation = self.presentation.clone();
        let Some(slide) = presentation.slides.get(self.current) else {
            return;
        };
        let per = page.width() / presentation.size.0.max(1) as f64;
        if self.cropping.is_some() {
            self.draw_crop(page);
            return;
        }
        self.draw_guides(page);
        self.draw_snap(page);
        self.draw_multi(page);
        self.draw_objects(page);
        let Some(shape_index) = self.selection.shape() else {
            return;
        };
        let Some(shape) = slide.shapes.get(shape_index) else {
            return;
        };
        let rect = Self::frame_rect(&shape.frame, page, per);
        let transform = shape_transform(shape, rect);
        let accent = self.style.accent;
        // Selected cells.
        self.draw_cell_selection(page);
        // Selected text and the caret: in the text's own turn, not mirrored.
        let frame_transform = transform;
        let transform = shapes::text_transform(shape, rect);
        if let Selection::Text {
            cell,
            anchor,
            caret,
            ..
        } = self.selection.clone()
            && let Some(laid) = self.text_layout(shape_index, cell)
        {
            // Where the text area starts (the frame, or the cell in it) and
            // how the text is turned there.
            let (rect, transform) = self
                .text_space(shape_index, cell)
                .unwrap_or((rect, transform));
            let (start, end) = (anchor.min(caret), anchor.max(caret));
            if start != end {
                let mut highlight = accent;
                highlight[3] = 0x50;
                self.ctx.set_paint(color(highlight));
                for para in laid.paras.iter() {
                    let i = para.index;
                    if i < start.para || i > end.para {
                        continue;
                    }
                    let Some(paragraph) = &para.laid else {
                        continue;
                    };
                    let from = if i == start.para { start.offset } else { 0 };
                    let to = if i == end.para {
                        end.offset
                    } else {
                        paragraph.text().len() + 1
                    };
                    for [x0, y0, x1, y1] in paragraph.rects(from..to.min(paragraph.text().len())) {
                        self.ctx.set_transform(transform);
                        self.ctx.fill_rect(&Rect::new(
                            rect.x0 + para.x + f64::from(x0),
                            rect.y0 + para.y + f64::from(y0),
                            rect.x0 + para.x + f64::from(x1),
                            rect.y0 + para.y + f64::from(y1),
                        ));
                    }
                }
            }
            let shown = self.shown_caret(caret);
            let piece = text_space::piece_of(&laid.paras, shown.para, shown.offset);
            if let Some(para) = piece.and_then(|at| laid.paras.get(at)) {
                let (x, y, h) = Self::caret_box(para, shown.offset);
                let bar = Rect::new(
                    rect.x0 + x,
                    rect.y0 + y,
                    rect.x0 + x + s.max(1.0),
                    rect.y0 + y + h,
                );
                if self.caret_on {
                    self.ctx.set_transform(transform);
                    self.ctx.set_paint(color(self.style.text_caret()));
                    self.ctx.fill_rect(&bar);
                }
                // The input method's rectangle is the caret's box on the
                // page: for text that runs down the page it lies across.
                let on_page = text_space::bounds(transform, bar);
                self.ime_area = (on_page.x0, on_page.y0, on_page.width(), on_page.height());
            }
            self.ctx.set_transform(Affine::IDENTITY);
        }
        // The frame and its handles.
        let transform = frame_transform;
        self.ctx.set_transform(transform);
        self.ctx.set_paint(color(accent));
        let line = (1.5 * s).round().max(1.0);
        self.ctx.set_stroke(if self.is_editing_text() {
            Stroke::new(line).with_dashes(0.0, [4.0 * s, 2.0 * s])
        } else {
            Stroke::new(line)
        });
        if shape.geometry == Geometry::Line {
            self.ctx.stroke_path(
                &vello_cpu::kurbo::Line::new((rect.x0, rect.y0), (rect.x1, rect.y1)).to_path(0.1),
            );
        } else {
            self.ctx.stroke_rect(&rect);
        }
        self.ctx.set_transform(Affine::IDENTITY);
        {
            let half = HANDLE * s / 2.0;
            for (_, at) in self.handles(shape) {
                let square = Rect::new(at.x - half, at.y - half, at.x + half, at.y + half);
                self.ctx.set_paint(color([0xff, 0xff, 0xff, 0xff]));
                self.ctx.fill_rect(&square);
                self.ctx.set_paint(color(accent));
                self.ctx.set_stroke(Stroke::new(s.max(1.0)));
                self.ctx.stroke_rect(&square);
            }
        }
        self.draw_rotation_handle();
        self.draw_adjust_handles();
    }
}

/// Caret movements.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaretMove {
    Left,
    Right,
    WordLeft,
    WordRight,
    Up,
    Down,
    LineStart,
    LineEnd,
    Start,
    End,
}

/// The text body of a new autoshape: centred, in the shape's text colour.
fn shape_body(look: &aster_slides::SlideLook, with_paragraph: bool) -> TextBody {
    let mut levels = (*look.text).clone();
    for level in &mut levels {
        level.color = Some(look.on_accent);
        level.align = SlideAlign::Center;
        level.list = None;
        level.margin = 0;
        level.indent = 0;
    }
    let mut body = TextBody {
        anchor: Anchor::Middle,
        levels: Some(Arc::new(levels)),
        ..TextBody::default()
    };
    if with_paragraph {
        body.ensure_paragraph();
    }
    body
}

/// Apply `format` to the text between `start` and `end` of `body`; whether
/// anything changed. `look` is how the text looks now (for the toggles).
pub(super) fn apply_text_format(
    body: &mut TextBody,
    start: TextPos,
    end: TextPos,
    format: &TextFormat,
    look: &TextLook,
) -> bool {
    let before = body.clone();
    let levels = body.level_looks();
    match format {
        TextFormat::Bold => body.format(start, end, |r| r.bold = !look.bold),
        TextFormat::Italic => body.format(start, end, |r| r.italic = !look.italic),
        TextFormat::Underline => body.format(start, end, |r| {
            r.underline = !look.underline;
            r.underline_kind = aster_slides::UnderlineKind::Single;
        }),
        TextFormat::Strike => body.format(start, end, |r| {
            r.strike = !look.strike;
            r.strike_double = false;
        }),
        TextFormat::Size(size) => {
            let size = size.clamp(1.0, 4000.0);
            body.format(start, end, |r| r.size = size)
        }
        TextFormat::SizeStep(up) => body.format(start, end, |r| r.size = size_step(r.size, *up)),
        TextFormat::Color(color) => {
            let paragraphs = body.paragraphs.clone();
            let mut para = start.para;
            body.format(start, end, |r| {
                let level = paragraphs
                    .get(para)
                    .map_or(0, |p| usize::from(p.level.min(8)));
                r.color = color.or(levels[level].color);
                let _ = &mut para;
            })
        }
        TextFormat::Align(align) => {
            for i in body.paragraphs_in(start, end) {
                body.paragraphs[i].align = *align;
            }
        }
        TextFormat::Bullets | TextFormat::Numbering => {
            let numbers = *format == TextFormat::Numbering;
            let on = if numbers {
                !look.numbered
            } else {
                !look.bullets
            };
            for i in body.paragraphs_in(start, end) {
                let paragraph = &mut body.paragraphs[i];
                let level_list = levels[usize::from(paragraph.level.min(8))].list.clone();
                paragraph.list = match (on, numbers) {
                    (false, _) => None,
                    (true, true) => Some(List::Number("arabicPeriod".into(), 1)),
                    (true, false) => match level_list {
                        Some(list @ List::Char(_)) => Some(list),
                        _ => Some(List::Char("•".into())),
                    },
                };
                // The bullet character is drawn in Arial unless the
                // level says another typeface.
                if on && !numbers && paragraph.bullet_look.font.is_none() {
                    paragraph.bullet_look.font = Some("Arial".into());
                }
                // A bulleted line hangs its bullet in a margin.
                if on && paragraph.margin == 0 {
                    paragraph.margin = 342_900;
                    paragraph.indent = -342_900;
                } else if !on
                    && paragraph.indent < 0
                    && levels[usize::from(paragraph.level.min(8))].list.is_none()
                {
                    paragraph.margin = levels[usize::from(paragraph.level.min(8))].margin;
                    paragraph.indent = levels[usize::from(paragraph.level.min(8))].indent;
                }
            }
            body.renumber();
        }
        TextFormat::LineSpacing(spacing) => {
            let spacing = match *spacing {
                LineSpacing::Percent(p) if p.is_finite() => {
                    LineSpacing::Percent(p.clamp(0.1, 9.99))
                }
                LineSpacing::Points(p) if p.is_finite() => {
                    LineSpacing::Points(p.clamp(0.0, 1584.0))
                }
                _ => return false,
            };
            for i in body.paragraphs_in(start, end) {
                body.paragraphs[i].line_spacing = spacing;
            }
        }
        TextFormat::SpaceBefore(points) | TextFormat::SpaceAfter(points) => {
            if !points.is_finite() {
                return false;
            }
            let space = ParaSpace::Points(points.clamp(0.0, 1584.0));
            for i in body.paragraphs_in(start, end) {
                match format {
                    TextFormat::SpaceBefore(_) => body.paragraphs[i].space_before = space,
                    _ => body.paragraphs[i].space_after = space,
                }
            }
        }
        TextFormat::Font(name) => {
            let name: String = name.chars().filter(|c| !c.is_control()).collect();
            let name = name.trim();
            if name.is_empty() || name.len() > 200 {
                return false;
            }
            body.format(start, end, |r| {
                r.font = Some(name.to_owned());
                r.east_asian_font = Some(name.to_owned());
            })
        }
        TextFormat::Superscript | TextFormat::Subscript => {
            let up = *format == TextFormat::Superscript;
            let on = if up { look.superscript } else { look.subscript };
            let value = match (on, up) {
                (true, _) => 0.0,
                (false, true) => 30.0,
                (false, false) => -25.0,
            };
            body.format(start, end, |r| r.baseline = value)
        }
        TextFormat::Indent(deeper) => {
            for i in body.paragraphs_in(start, end) {
                let paragraph = &mut body.paragraphs[i];
                let level = if *deeper {
                    (paragraph.level + 1).min(8)
                } else {
                    paragraph.level.saturating_sub(1)
                };
                if level != paragraph.level {
                    paragraph.move_to_level(level, &levels);
                }
            }
            body.renumber();
        }
    }
    *body != before
}

/// How the text from `start` to `end` of a body looks (the first character
/// of the range gives bold, size and the like; spacing and font are `None`
/// when the paragraphs or runs of the range differ).
pub(super) fn look_of_range(body: &TextBody, start: TextPos, end: TextPos) -> Option<TextLook> {
    let (start, end) = body.command_range(start, end);
    let run = if start == end {
        body.run_at(start)?.clone()
    } else {
        // The first character of the range.
        let at = body.after(start).unwrap_or(start);
        body.run_at(at)?.clone()
    };
    let paragraph = body.paragraphs.get(start.para)?;
    let same = |value: &dyn Fn(&Paragraph) -> String| {
        let mut all = body
            .paragraphs_in(start, end)
            .filter_map(|i| body.paragraphs.get(i))
            .map(value);
        let first = all.next();
        all.all(|v| Some(&v) == first.as_ref())
    };
    let spaced = |f: fn(&Paragraph) -> String| same(&f);
    let mut faces = body.runs_in(start, end).into_iter().map(drawn_font);
    let first_face = faces.next().flatten();
    let font = if faces.all(|f| f == first_face) {
        first_face
    } else {
        None
    };
    Some(TextLook {
        bold: run.bold,
        italic: run.italic,
        underline: run.underline,
        strike: run.strike,
        size: run.size,
        color: run.color,
        align: paragraph.align,
        bullets: matches!(paragraph.list, Some(List::Char(_))),
        numbered: matches!(paragraph.list, Some(List::Number(..))),
        line_spacing: spaced(|p| format!("{:?}", p.line_spacing)).then_some(paragraph.line_spacing),
        space_before: spaced(|p| format!("{:?}", p.space_before)).then_some(paragraph.space_before),
        space_after: spaced(|p| format!("{:?}", p.space_after)).then_some(paragraph.space_after),
        font,
        superscript: run.baseline > 0.0,
        subscript: run.baseline < 0.0,
    })
}

/// The common look of several texts: the first one's, with what differs
/// among them (spacing, font) left as `None`.
pub(super) fn merge_looks(looks: impl IntoIterator<Item = TextLook>) -> Option<TextLook> {
    let mut looks = looks.into_iter();
    let mut common = looks.next()?;
    for look in looks {
        if look.line_spacing != common.line_spacing {
            common.line_spacing = None;
        }
        if look.space_before != common.space_before {
            common.space_before = None;
        }
        if look.space_after != common.space_after {
            common.space_after = None;
        }
        if look.font != common.font {
            common.font = None;
        }
    }
    Some(common)
}

/// The typeface a run is drawn in: the East Asian one for East Asian text.
fn drawn_font(run: &aster_slides::Run) -> Option<String> {
    let east = run.text.chars().any(|c| c >= '\u{2E80}');
    if east {
        run.east_asian_font.clone().or_else(|| run.font.clone())
    } else {
        run.font.clone()
    }
}

fn size_step(size: f32, up: bool) -> f32 {
    if up {
        SIZES.into_iter().find(|s| *s > size).unwrap_or(size + 12.0)
    } else {
        SIZES
            .into_iter()
            .rev()
            .find(|s| *s < size)
            .unwrap_or((size - 1.0).max(1.0))
    }
}

/// A frame resized by dragging `handle` by `delta` EMU (in the shape's own
/// axes). `keep` keeps its proportions; lines may be flat.
fn resize(frame: Frame, handle: Handle, delta: Vec2, keep: bool, line: bool) -> Frame {
    let (fx, fy) = handle.at();
    let (mut x0, mut y0) = (frame.x as f64, frame.y as f64);
    let (mut x1, mut y1) = (x0 + frame.width as f64, y0 + frame.height as f64);
    if fx == 0.0 {
        x0 += delta.x;
    } else if fx == 1.0 {
        x1 += delta.x;
    }
    if fy == 0.0 {
        y0 += delta.y;
    } else if fy == 1.0 {
        y1 += delta.y;
    }
    let least = if line { 0.0 } else { 12_700.0 };
    if x1 - x0 < least {
        if fx == 0.0 {
            x0 = x1 - least;
        } else {
            x1 = x0 + least;
        }
    }
    if y1 - y0 < least {
        if fy == 0.0 {
            y0 = y1 - least;
        } else {
            y1 = y0 + least;
        }
    }
    let corner = fx != 0.5 && fy != 0.5;
    if keep && corner && frame.width > 0 && frame.height > 0 {
        let ratio = frame.width as f64 / frame.height as f64;
        let (w, h) = (x1 - x0, y1 - y0);
        let (w, h) = if w / ratio > h {
            (w, w / ratio)
        } else {
            (h * ratio, h)
        };
        if fx == 0.0 {
            x0 = x1 - w;
        } else {
            x1 = x0 + w;
        }
        if fy == 0.0 {
            y0 = y1 - h;
        } else {
            y1 = y0 + h;
        }
    }
    Frame::new(
        x0.round() as i64,
        y0.round() as i64,
        (x1 - x0).round() as i64,
        (y1 - y0).round() as i64,
    )
}

/// Where the point `(ax, ay)` (shares of the frame) lies on the page, in
/// EMU, after the shape's flips and rotation about the frame's centre.
fn page_point(frame: Frame, at: (f64, f64), rotation: f64, flips: (bool, bool)) -> (f64, f64) {
    let mut dx = frame.width as f64 * (at.0 - 0.5);
    let mut dy = frame.height as f64 * (at.1 - 0.5);
    if flips.0 {
        dx = -dx;
    }
    if flips.1 {
        dy = -dy;
    }
    let (sin, cos) = rotation.to_radians().sin_cos();
    (
        frame.x as f64 + frame.width as f64 / 2.0 + dx * cos - dy * sin,
        frame.y as f64 + frame.height as f64 / 2.0 + dx * sin + dy * cos,
    )
}

/// A resized frame moved so that the point opposite the dragged handle stays
/// where it was on the page. A rotated or flipped shape turns about the
/// centre of its frame, so changing the size would otherwise move it.
fn keep_anchor(
    old: Frame,
    new: Frame,
    handle: Handle,
    rotation: f64,
    flips: (bool, bool),
) -> Frame {
    if rotation == 0.0 && flips == (false, false) {
        return new;
    }
    let (fx, fy) = handle.at();
    let anchor = (1.0 - fx, 1.0 - fy);
    let before = page_point(old, anchor, rotation, flips);
    let after = page_point(new, anchor, rotation, flips);
    Frame::new(
        (new.x as f64 + before.0 - after.0).round() as i64,
        (new.y as f64 + before.1 - after.1).round() as i64,
        new.width,
        new.height,
    )
}

fn distance_to_segment(p: Point, a: Point, b: Point) -> f64 {
    let ab = b - a;
    let length = ab.hypot2();
    if length == 0.0 {
        return (p - a).hypot();
    }
    let t = ((p - a).dot(ab) / length).clamp(0.0, 1.0);
    (p - (a + ab * t)).hypot()
}

impl super::SlideStyle {
    /// The caret's colour on a slide, which is drawn in its own colours.
    fn text_caret(&self) -> [u8; 4] {
        [0x10, 0x10, 0x10, 0xff]
    }
}

use aster_slides::Presentation;

#[cfg(test)]
mod tests {
    use super::*;

    const THUMB_GAP_FOR_TESTS: f64 = 14.0;

    const NAMES: [&str; 5] = [
        "Title Slide",
        "Title and Content",
        "Section Header",
        "Title Only",
        "Blank",
    ];

    fn view() -> SlideView {
        let bytes = aster_ooxml::pptx_save::blank::presentation(&NAMES);
        let presentation = aster_ooxml::pptx::read(bytes).unwrap();
        let mut view = SlideView::new(Arc::new(presentation));
        view.resize(1600, 1000, 1.0);
        view.render();
        view
    }

    /// Where a point of the slide (EMU) is on screen.
    fn at(view: &SlideView, x: i64, y: i64) -> (f64, f64) {
        let (page, per) = view.page();
        (page.x0 + x as f64 * per, page.y0 + y as f64 * per)
    }

    fn click(view: &mut SlideView, x: i64, y: i64) {
        let (x, y) = at(view, x, y);
        view.press(x, y, false, 1);
        view.release();
    }

    fn title(view: &SlideView) -> String {
        view.presentation().slides[view.current()].shapes[0]
            .text
            .as_ref()
            .unwrap()
            .plain_text()
    }

    #[test]
    fn a_click_puts_the_caret_in_a_placeholder_and_compositions_go_in() {
        let mut view = view();
        assert!(!view.is_modified());
        // The middle of the title placeholder.
        click(&mut view, 6_000_000, 2_300_000);
        assert!(view.is_editing_text());
        assert!(view.ime(ImeEvent::Preedit {
            text: "とうきょう".into(),
            cursor: Some((3, 3)),
        }));
        assert!(view.is_composing());
        // Not typed yet: still the file's text, and the caret is drawn.
        assert_eq!(title(&view), "");
        view.render();
        let (x, y, _, h) = view.ime_cursor_area();
        assert!(x > 0.0 && y > 0.0 && h > 0.0);
        view.ime(ImeEvent::Commit("東京".into()));
        assert_eq!(title(&view), "東京");
        assert!(view.type_text("タワー"));
        assert!(view.type_text("!"));
        assert_eq!(title(&view), "東京タワー!");
        assert!(view.is_modified());
        // Typing joins one step.
        assert!(view.undo());
        assert_eq!(title(&view), "");
        assert!(!view.is_modified());
        assert!(view.redo());
        assert_eq!(title(&view), "東京タワー!");
        // Enter, Backspace, a line break.
        view.enter(false);
        view.type_text("second");
        assert_eq!(title(&view), "東京タワー!\nsecond");
        view.move_caret(CaretMove::LineStart, false);
        view.delete(false);
        assert_eq!(title(&view), "東京タワー!second");
        view.enter(true);
        let body = view.presentation().slides[0].shapes[0]
            .text
            .clone()
            .unwrap();
        assert_eq!(body.paragraphs.len(), 1);
        assert_eq!(body.paragraphs[0].text(), "東京タワー!\nsecond");
        // Selecting and replacing.
        view.select_all();
        assert_eq!(view.copy(false).as_deref(), Some("東京タワー!\nsecond"));
        view.type_text("x");
        assert_eq!(title(&view), "x");
        assert!(view.escape());
        assert_eq!(view.selection(), &Selection::Shape(0));
    }

    #[test]
    fn shapes_move_resize_and_order_with_undo() {
        let mut view = view();
        assert!(view.insert_shape(NewShape::Rect));
        let index = view.selection().shape().unwrap();
        let frame = view.presentation().slides[0].shapes[index].frame;
        // Drag from its middle.
        let middle = (frame.x + frame.width / 2, frame.y + frame.height / 2);
        let (x, y) = at(&view, middle.0, middle.1);
        view.press(x, y, false, 1);
        view.drag(x + 100.0, y + 50.0, false);
        assert!(view.release());
        let moved = view.presentation().slides[0].shapes[index].frame;
        assert!(moved.x > frame.x && moved.y > frame.y);
        assert_eq!((moved.width, moved.height), (frame.width, frame.height));
        // The bottom right handle with Shift: twice as wide, still 4:3.
        let (x, y) = at(&view, moved.x + moved.width, moved.y + moved.height);
        view.press(x, y, true, 1);
        let (_, per) = view.page();
        view.drag(x + frame.width as f64 * per, y, true);
        view.release();
        let resized = view.presentation().slides[0].shapes[index].frame;
        assert!(
            (resized.width - 2 * frame.width).abs() < 20_000,
            "{resized:?}"
        );
        assert!(
            (resized.height * 4 - resized.width * 3).abs() < 40_000,
            "{resized:?}"
        );
        assert!(view.undo());
        assert_eq!(view.presentation().slides[0].shapes[index].frame, moved);
        assert!(view.undo());
        assert_eq!(view.presentation().slides[0].shapes[index].frame, frame);
        // To the back: behind the placeholders.
        view.selection = Selection::Shape(index);
        assert!(view.order_shape(false));
        assert_eq!(
            view.presentation().slides[0].shapes[0].geometry,
            Geometry::Rect
        );
        assert!(view.duplicate_shape());
        assert_eq!(view.presentation().slides[0].shapes.len(), 4);
        assert!(view.delete(false));
        assert_eq!(view.presentation().slides[0].shapes.len(), 3);
    }

    /// The page position (EMU) of a share of a frame, as drawn on screen.
    fn drawn_point(view: &SlideView, shape: usize, share: (f64, f64)) -> (f64, f64) {
        let found = &view.presentation().slides[0].shapes[shape];
        let (page, per) = view.page();
        let (rect, transform) = view.placed(found);
        let p = transform
            * Point::new(
                rect.x0 + rect.width() * share.0,
                rect.y0 + rect.height() * share.1,
            );
        ((p.x - page.x0) / per, (p.y - page.y0) / per)
    }

    /// Drag `handle` of a rotated and flipped rectangle: the opposite point
    /// must stay where it is on the page.
    fn drag_keeps_anchor(rotation: f64, flips: (bool, bool), handle: Handle, by: (f64, f64)) {
        let mut view = view();
        assert!(view.insert_shape(NewShape::Rect));
        let index = view.selection().shape().unwrap();
        {
            let slide = &mut Arc::make_mut(&mut view.presentation).slides[0];
            let shape = &mut slide.shapes[index];
            shape.rotation = rotation;
            shape.flip_h = flips.0;
            shape.flip_v = flips.1;
        }
        let (fx, fy) = handle.at();
        let anchor = (1.0 - fx, 1.0 - fy);
        let before = drawn_point(&view, index, anchor);
        let size = view.presentation().slides[0].shapes[index].frame;
        let grab = {
            let found = &view.presentation().slides[0].shapes[index];
            view.handles(found)
                .into_iter()
                .find(|(h, _)| *h == handle)
                .unwrap()
                .1
        };
        view.press(grab.x, grab.y, false, 1);
        view.drag(grab.x + by.0, grab.y + by.1, false);
        view.release();
        let after = drawn_point(&view, index, anchor);
        let now = view.presentation().slides[0].shapes[index].frame;
        assert_ne!((now.width, now.height), (size.width, size.height));
        assert!((before.0 - after.0).abs() <= 2.0, "{before:?} {after:?}");
        assert!((before.1 - after.1).abs() <= 2.0, "{before:?} {after:?}");
    }

    #[test]
    fn resizing_a_rotated_shape_keeps_the_opposite_point_fixed() {
        for handle in Handle::ALL {
            drag_keeps_anchor(30.0, (false, false), handle, (47.0, 31.0));
            drag_keeps_anchor(30.0, (true, false), handle, (-25.0, 40.0));
            drag_keeps_anchor(-70.0, (true, true), handle, (33.0, -20.0));
            drag_keeps_anchor(0.0, (false, true), handle, (20.0, 30.0));
        }
    }

    #[test]
    fn unrotated_shapes_resize_exactly_as_before() {
        let old = Frame::new(1_000_000, 2_000_000, 3_000_000, 1_500_000);
        let new = resize(
            old,
            Handle::BottomRight,
            Vec2::new(500_000.0, 70_000.0),
            false,
            false,
        );
        assert_eq!(
            keep_anchor(old, new, Handle::BottomRight, 0.0, (false, false)),
            new
        );
        assert_eq!(new, Frame::new(1_000_000, 2_000_000, 3_500_000, 1_570_000));
        // Without rotation the anchor of a flipped-free frame never moves it.
        let new = resize(
            old,
            Handle::TopLeft,
            Vec2::new(-200_000.0, -100_000.0),
            false,
            false,
        );
        assert_eq!((new.x, new.y), (800_000, 1_900_000));
    }

    #[test]
    fn text_boxes_grow_and_formats_apply_to_the_selection() {
        let mut view = view();
        assert!(view.insert_shape(NewShape::TextBox));
        assert!(view.is_editing_text());
        let index = view.selection().shape().unwrap();
        let before = view.presentation().slides[0].shapes[index].frame.height;
        view.type_text("one");
        view.enter(false);
        view.type_text("two");
        let after = view.presentation().slides[0].shapes[index].frame.height;
        assert!(after > before, "{before} {after}");
        view.select_all();
        assert!(view.format(TextFormat::Bold));
        assert!(view.format(TextFormat::SizeStep(true)));
        assert!(view.format(TextFormat::Numbering));
        let body = view.presentation().slides[0].shapes[index]
            .text
            .clone()
            .unwrap();
        assert!(
            body.paragraphs
                .iter()
                .all(|p| p.runs[0].bold && p.runs[0].size == 20.0)
        );
        assert_eq!(body.paragraphs[1].bullet.as_deref(), Some("2."));
        let look = view.look().unwrap();
        assert!(look.bold && look.numbered);
        assert!(view.format(TextFormat::Indent(true)));
        let body = view.presentation().slides[0].shapes[index]
            .text
            .clone()
            .unwrap();
        assert_eq!(body.paragraphs[0].level, 1);
    }

    #[test]
    fn slides_are_added_copied_moved_and_deleted_with_undo() {
        let mut view = view();
        assert!(view.add_slide(1));
        assert_eq!((view.count(), view.current()), (2, 1));
        assert!(view.duplicate_slide());
        assert_eq!((view.count(), view.current()), (3, 2));
        assert!(view.presentation().slides[2].source.is_none());
        assert!(view.move_slide(2, 0));
        assert_eq!(view.current(), 0);
        assert!(view.delete_slide());
        assert_eq!(view.count(), 2);
        assert!(view.set_notes("メモ"));
        assert!(view.set_notes("メモです"));
        assert_eq!(
            view.presentation().slides[0].notes.as_deref(),
            Some("メモです")
        );
        assert!(view.undo());
        assert_eq!(view.presentation().slides[0].notes, None);
        for _ in 0..4 {
            assert!(view.undo());
        }
        assert_eq!(view.count(), 1);
        assert!(!view.is_modified());
        // A thumbnail dragged below the next one moves there.
        assert!(view.add_slide(1));
        let pitch = view.thumb_pitch();
        let y0 = THUMB_GAP_FOR_TESTS + pitch * 0.5;
        view.press(100.0, y0, false, 1);
        view.drag(100.0, y0 + pitch * 1.2, false);
        assert!(view.release());
        assert_eq!(view.current(), 1);
        assert_eq!(view.presentation().slides[1].layout, Some(0));
    }

    #[test]
    fn the_show_skips_hidden_slides_and_ends() {
        let mut view = view();
        view.add_slide(1);
        view.add_slide(1);
        Arc::make_mut(&mut view.presentation).slides[1].hidden = true;
        view.go_to(0);
        view.start_show();
        assert!(view.is_presenting());
        assert_eq!(view.show_step(true), Some(2));
        assert_eq!(view.show_step(false), Some(0));
        view.go_to(2);
        assert_eq!(view.show_step(true), None);
        assert!(!view.is_presenting());
    }

    #[test]
    fn resizing_keeps_proportions_and_a_least_size() {
        let frame = Frame::new(0, 0, 200_000, 100_000);
        let wider = resize(
            frame,
            Handle::Right,
            Vec2::new(100_000.0, 50.0),
            false,
            false,
        );
        assert_eq!(wider, Frame::new(0, 0, 300_000, 100_000));
        let kept = resize(
            frame,
            Handle::BottomRight,
            Vec2::new(200_000.0, 0.0),
            true,
            false,
        );
        assert_eq!(kept, Frame::new(0, 0, 400_000, 200_000));
        let from_left = resize(
            frame,
            Handle::TopLeft,
            Vec2::new(-200_000.0, 0.0),
            true,
            false,
        );
        assert_eq!(from_left, Frame::new(-200_000, -100_000, 400_000, 200_000));
        let crushed = resize(frame, Handle::Left, Vec2::new(500_000.0, 0.0), false, false);
        assert_eq!(crushed.width, 12_700);
        assert_eq!(size_step(18.0, true), 20.0);
        assert_eq!(size_step(8.0, false), 7.0);
    }

    /// The title holds "alpha beta gamma"; returns the screen point at the
    /// middle of the given word (byte range).
    fn title_with_words(view: &mut SlideView) {
        click(view, 6_000_000, 2_300_000);
        view.type_text("alpha beta gamma");
        view.render();
    }

    fn word_point(view: &mut SlideView, offset: usize) -> (f64, f64) {
        let Selection::Text { shape, .. } = view.selection().clone() else {
            panic!("no text selection");
        };
        let laid = view.text_layout(shape, None).unwrap();
        let para = &laid.paras[0];
        let (x, y, h) = SlideView::caret_box(para, offset);
        let found = &view.presentation().slides[view.current()].shapes[shape];
        let (rect, transform) = view.placed(found);
        let local = Point::new(rect.x0 + x + 1.0, rect.y0 + y + h / 2.0);
        let screen = transform * local;
        (screen.x, screen.y)
    }

    fn text_selection(view: &SlideView) -> (usize, usize) {
        match view.selection() {
            Selection::Text { anchor, caret, .. } => (anchor.offset, caret.offset),
            other => panic!("not a text selection: {other:?}"),
        }
    }

    #[test]
    fn a_drag_after_a_double_click_keeps_and_extends_by_words() {
        let mut view = view();
        title_with_words(&mut view);
        // Inside "beta" (offsets 6..10), a little after its start.
        let (x, y) = word_point(&mut view, 8);
        view.press(x, y, false, 2);
        assert_eq!(text_selection(&view), (6, 10));
        // A move event at the same spot changes nothing.
        view.drag(x, y, false);
        assert_eq!(text_selection(&view), (6, 10));
        // To a later word: to its end.
        let (gx, gy) = word_point(&mut view, 13);
        view.drag(gx, gy, false);
        assert_eq!(text_selection(&view), (6, 16));
        // Back inside the first word: the word again.
        view.drag(x, y, false);
        assert_eq!(text_selection(&view), (6, 10));
        // To an earlier word: to its start, anchored at the end of "beta".
        let (ax, ay) = word_point(&mut view, 2);
        view.drag(ax, ay, false);
        assert_eq!(text_selection(&view), (10, 0));
        view.release();
    }

    #[test]
    fn a_drag_after_a_triple_click_keeps_the_paragraph() {
        let mut view = view();
        title_with_words(&mut view);
        let (x, y) = word_point(&mut view, 8);
        view.press(x, y, false, 3);
        assert_eq!(text_selection(&view), (0, 16));
        view.drag(x, y, false);
        assert_eq!(text_selection(&view), (0, 16));
        view.release();
    }

    #[test]
    fn a_drag_after_a_single_click_goes_by_characters() {
        let mut view = view();
        title_with_words(&mut view);
        let (x, y) = word_point(&mut view, 8);
        view.press(x, y, false, 1);
        let (_, caret) = text_selection(&view);
        let (gx, gy) = word_point(&mut view, 13);
        view.drag(gx, gy, false);
        let (anchor, end) = text_selection(&view);
        assert_eq!(anchor, caret);
        assert!((12..=14).contains(&end), "{end}");
        view.release();
    }
}
