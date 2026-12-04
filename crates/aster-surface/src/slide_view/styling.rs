//! Commands for how a shape looks: its fill, its outline (colour, width,
//! dash), the arrowheads of a line, and its turn (rotate, flip).
//!
//! They act on every shape of the selection (`Selection::shapes`) that can
//! take them. Text boxes, placeholders and autoshapes take a fill and an
//! outline; lines and pictures an outline only; tables, charts, other
//! graphics and the shapes of the layout and master take nothing. A caret in
//! a shape's text counts as that shape being selected. A command that has
//! nothing to act on, or changes nothing, returns false and leaves no step
//! of undo; every other is one step. Like the text commands they commit a
//! composition first (see `SlideView::format`).

use aster_slides::{Arrow, Dash, Fill, Geometry, Outline, Rgba, Role, Shape};

use super::SlideView;

/// Outline widths, points.
pub const MIN_LINE_POINTS: f64 = 0.25;
pub const MAX_LINE_POINTS: f64 = 100.0;

/// What the selected shapes are filled with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FillState {
    None,
    Solid(Rgba),
    /// A gradient or a picture.
    Other,
    /// The shapes differ.
    Mixed,
}

/// An outline: colour, width in points and how it is dashed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LineStyle {
    pub color: Rgba,
    pub width: f64,
    pub dash: Dash,
}

/// The arrowheads of a line: at its start and at its end.
pub type LineEnds = (Option<Arrow>, Option<Arrow>);

/// Whether the shape takes a fill: a text box, placeholder or autoshape
/// that is not a line.
pub(super) fn takes_fill(shape: &Shape) -> bool {
    !shape.inherited
        && matches!(
            shape.role,
            Role::Shape | Role::Title | Role::Body | Role::Footer
        )
        && shape.geometry != Geometry::Line
}

/// Whether the shape takes an outline: the shapes that take a fill, lines
/// and pictures.
pub(super) fn takes_line(shape: &Shape) -> bool {
    !shape.inherited
        && matches!(
            shape.role,
            Role::Shape | Role::Title | Role::Body | Role::Footer | Role::Picture
        )
}

/// Whether the shape can turn: everything that can be selected but tables,
/// charts and other graphic frames, which PowerPoint does not turn either.
fn takes_turn(shape: &Shape) -> bool {
    !shape.inherited && !matches!(shape.role, Role::Table | Role::Chart | Role::Graphic)
}

fn points(emu: i64) -> f64 {
    emu as f64 / aster_slides::EMU_PER_POINT
}

/// Degrees in `[0, 360)`.
pub(super) fn normalise(degrees: f64) -> f64 {
    if !degrees.is_finite() {
        return 0.0;
    }
    let turned = degrees.rem_euclid(360.0);
    // 60000ths of a degree are what the file keeps.
    let rounded = (turned * 60_000.0).round() / 60_000.0;
    if rounded >= 360.0 { 0.0 } else { rounded }
}

/// What two shapes' fills make together.
fn merge_fill(before: Option<FillState>, this: FillState) -> FillState {
    match before {
        None => this,
        Some(before) if before == this && before != FillState::Other => before,
        Some(FillState::Other) if this == FillState::Other => FillState::Other,
        Some(_) => FillState::Mixed,
    }
}

impl SlideView {
    /// The selected shapes that `takes` says yes to.
    fn styled(&self, takes: fn(&Shape) -> bool) -> Vec<usize> {
        let Some(slide) = self.presentation.slides.get(self.current) else {
            return Vec::new();
        };
        self.selection
            .shapes()
            .into_iter()
            .filter(|&i| slide.shapes.get(i).is_some_and(takes))
            .collect()
    }

    fn shape_at_index(&self, index: usize) -> Option<&Shape> {
        self.presentation
            .slides
            .get(self.current)
            .and_then(|slide| slide.shapes.get(index))
    }

    // --- Fill ---

    /// Whether [`SlideView::set_shape_fill`] has a shape to act on.
    pub fn can_set_fill(&self) -> bool {
        !self.styled(takes_fill).is_empty() || !self.cell_ranges().is_empty()
    }

    /// What the selected shapes that take a fill are filled with; `None`
    /// when the selection has none.
    pub fn shape_fill(&self) -> Option<FillState> {
        let mut state: Option<FillState> = None;
        for index in self.styled(takes_fill) {
            let shape = self.shape_at_index(index)?;
            let this = match &shape.fill {
                None => FillState::None,
                Some(Fill::Solid(color)) => FillState::Solid(*color),
                Some(_) => FillState::Other,
            };
            state = Some(merge_fill(state, this));
        }
        // The cells of a table, or of its selected range.
        for (index, range) in self.cell_ranges() {
            let table = self.shape_at_index(index)?.table.as_ref()?;
            for at in super::editing::tables_origins(table, range) {
                let this = match table.cell(at).map(|c| &c.fill) {
                    Some(Some(Fill::Solid(color))) => FillState::Solid(*color),
                    Some(Some(_)) => FillState::Other,
                    _ => FillState::None,
                };
                state = Some(merge_fill(state, this));
            }
        }
        state
    }

    /// Fill the selected shapes with a solid colour (any RGB), or with
    /// nothing. False where there is no shape that takes a fill or they all
    /// have it already.
    pub fn set_shape_fill(&mut self, fill: Option<Rgba>) -> bool {
        self.commit_preedit();
        let targets = self.styled(takes_fill);
        let ranges = self.cell_ranges();
        if targets.is_empty() && ranges.is_empty() {
            return false;
        }
        let wanted = fill.map(Fill::Solid);
        self.edit(None, move |slide, _, _| {
            let mut changed = false;
            for (index, range) in &ranges {
                if let Some(table) = slide.shapes.get_mut(*index).and_then(|s| s.table.as_mut()) {
                    changed |= table.set_fill(*range, Some(wanted.clone()));
                }
            }
            for &index in &targets {
                if let Some(shape) = slide.shapes.get_mut(index)
                    && takes_fill(shape)
                    && shape.fill != wanted
                {
                    shape.fill = wanted.clone();
                    changed = true;
                }
            }
            changed
        })
    }

    // --- Outline ---

    /// Whether [`SlideView::set_shape_line`] has a shape to act on.
    pub fn can_set_line(&self) -> bool {
        !self.styled(takes_line).is_empty()
    }

    /// The outline of the selected shapes that take one: `Some(None)` for
    /// none, `None` when the selection has no such shape. For several
    /// shapes, the first one's.
    pub fn shape_line(&self) -> Option<Option<LineStyle>> {
        let index = *self.styled(takes_line).first()?;
        let shape = self.shape_at_index(index)?;
        Some(shape.line.map(|line| LineStyle {
            color: line.color,
            width: points(line.width),
            dash: line.dash,
        }))
    }

    /// Give the selected shapes an outline (width 0.25 to 100 points), or
    /// none. The arrowheads of a line stay. False where there is no shape
    /// that takes an outline or they all have it already.
    pub fn set_shape_line(&mut self, line: Option<LineStyle>) -> bool {
        self.commit_preedit();
        let targets = self.styled(takes_line);
        if targets.is_empty() {
            return false;
        }
        self.edit(None, move |slide, _, _| {
            let mut changed = false;
            for &index in &targets {
                let Some(shape) = slide.shapes.get_mut(index).filter(|s| takes_line(s)) else {
                    continue;
                };
                let wanted = line.map(|style| {
                    let width = if style.width.is_finite() {
                        style.width.clamp(MIN_LINE_POINTS, MAX_LINE_POINTS)
                    } else {
                        1.0
                    };
                    let kept = shape.line;
                    Outline {
                        color: style.color,
                        width: (width * aster_slides::EMU_PER_POINT).round() as i64,
                        dash: style.dash,
                        head: kept.and_then(|k| k.head),
                        tail: kept.and_then(|k| k.tail),
                    }
                });
                if shape.line != wanted {
                    shape.line = wanted;
                    changed = true;
                }
            }
            changed
        })
    }

    // --- Arrowheads ---

    fn line_targets(&self) -> Vec<usize> {
        self.styled(|shape| {
            !shape.inherited && shape.geometry == Geometry::Line && shape.line.is_some()
        })
    }

    /// Whether [`SlideView::set_line_ends`] has a line to act on: a line
    /// that has an outline.
    pub fn can_set_line_ends(&self) -> bool {
        !self.line_targets().is_empty()
    }

    /// The arrowheads at the start and the end of the first selected line;
    /// `None` when the selection has no line.
    pub fn line_ends(&self) -> Option<LineEnds> {
        let index = *self.line_targets().first()?;
        let line = self.shape_at_index(index)?.line?;
        Some((line.head, line.tail))
    }

    /// Put arrowheads (or none) at the start (`head`) and the end (`tail`)
    /// of the selected lines. False where there is no line or they have
    /// these already.
    pub fn set_line_ends(&mut self, head: Option<Arrow>, tail: Option<Arrow>) -> bool {
        self.commit_preedit();
        let targets = self.line_targets();
        if targets.is_empty() {
            return false;
        }
        self.edit(None, move |slide, _, _| {
            let mut changed = false;
            for &index in &targets {
                if let Some(line) = slide
                    .shapes
                    .get_mut(index)
                    .and_then(|shape| shape.line.as_mut())
                    && (line.head != head || line.tail != tail)
                {
                    line.head = head;
                    line.tail = tail;
                    changed = true;
                }
            }
            changed
        })
    }

    // --- Rotate and flip ---

    /// Whether [`SlideView::rotate_by`] and [`SlideView::flip`] have a
    /// shape to act on.
    pub fn can_rotate(&self) -> bool {
        self.group_can_turn() || !self.styled(takes_turn).is_empty()
    }

    /// The rotation of the first selected shape that can turn, degrees
    /// clockwise in `[0, 360)`; `None` when none can.
    pub fn rotation(&self) -> Option<f64> {
        if let Some(pose) = self.selected_group_pose() {
            return Some(normalise(pose.rotation));
        }
        let index = *self.styled(takes_turn).first()?;
        Some(normalise(self.shape_at_index(index)?.rotation))
    }

    /// Whether the first selected shape that can turn is flipped
    /// (horizontally, vertically).
    pub fn flips(&self) -> Option<(bool, bool)> {
        if let Some(pose) = self.selected_group_pose() {
            return Some((pose.flip_h, pose.flip_v));
        }
        let index = *self.styled(takes_turn).first()?;
        let shape = self.shape_at_index(index)?;
        Some((shape.flip_h, shape.flip_v))
    }

    /// Turn the selected shapes by `degrees` clockwise (negative for
    /// anticlockwise) about their centres: 90 and -90 are the menu's turns
    /// to the right and to the left. False where no shape can turn or
    /// `degrees` is a whole number of turns.
    pub fn rotate_by(&mut self, degrees: f64) -> bool {
        self.commit_preedit();
        if degrees.is_finite()
            && let Some(done) = self.turn_objects(|pose| {
                pose.rotation = normalise(pose.rotation + degrees);
                true
            })
        {
            return done;
        }
        let targets = self.styled(takes_turn);
        if targets.is_empty() || !degrees.is_finite() {
            return false;
        }
        self.edit(None, move |slide, _, _| {
            let mut changed = false;
            for &index in &targets {
                if let Some(shape) = slide.shapes.get_mut(index).filter(|s| takes_turn(s)) {
                    let turned = normalise(shape.rotation + degrees);
                    if turned != normalise(shape.rotation) {
                        shape.rotation = turned;
                        changed = true;
                    }
                }
            }
            changed
        })
    }

    /// Turn the selected shapes to an exact rotation, degrees clockwise.
    pub fn set_rotation(&mut self, degrees: f64) -> bool {
        self.commit_preedit();
        if degrees.is_finite()
            && let Some(done) = self.turn_objects(|pose| {
                pose.rotation = normalise(degrees);
                true
            })
        {
            return done;
        }
        let targets = self.styled(takes_turn);
        if targets.is_empty() || !degrees.is_finite() {
            return false;
        }
        let wanted = normalise(degrees);
        self.edit(None, move |slide, _, _| {
            let mut changed = false;
            for &index in &targets {
                if let Some(shape) = slide.shapes.get_mut(index).filter(|s| takes_turn(s))
                    && normalise(shape.rotation) != wanted
                {
                    shape.rotation = wanted;
                    changed = true;
                }
            }
            changed
        })
    }

    /// Mirror the selected shapes left to right (`horizontal`) or top to
    /// bottom, as they look on the slide. A shape is drawn flipped first and
    /// turned after, so a mirror on the slide toggles the flag and mirrors
    /// the turn as well: a shape turned by 30 degrees and flipped left to
    /// right is turned by 330 and has its flag toggled. False where no shape
    /// can turn.
    pub fn flip(&mut self, horizontal: bool) -> bool {
        self.commit_preedit();
        if let Some(done) = self.turn_objects(|pose| {
            if horizontal {
                pose.flip_h = !pose.flip_h;
            } else {
                pose.flip_v = !pose.flip_v;
            }
            pose.rotation = normalise(-pose.rotation);
            true
        }) {
            return done;
        }
        let targets = self.styled(takes_turn);
        if targets.is_empty() {
            return false;
        }
        self.edit(None, move |slide, _, _| {
            for &index in &targets {
                let Some(shape) = slide.shapes.get_mut(index).filter(|s| takes_turn(s)) else {
                    continue;
                };
                if horizontal {
                    shape.flip_h = !shape.flip_h;
                } else {
                    shape.flip_v = !shape.flip_v;
                }
                shape.rotation = normalise(-shape.rotation);
            }
            true
        })
    }
}
