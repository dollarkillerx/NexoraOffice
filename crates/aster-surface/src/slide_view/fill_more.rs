//! Gradients of every kind, picture fills and the fills of a slide's
//! background, as commands (what PowerPoint's "Format Shape" pane sets).
//!
//! They act like the other look commands (see `styling` and `fill_commands`):
//! on every shape of the selection that takes a fill (members of selected
//! groups included) and on the cells of a selected table or range, never on
//! a line (a line has no fill, like with a solid colour). They commit a
//! composition first, are one step of undo, and return false (leaving no
//! step) where there is nothing to act on or nothing would change. The
//! commands that change one property of a gradient (kind, angle, focus,
//! stops, ...) act only on the targets that have a gradient already and keep
//! the rest of each gradient, so a mixed selection can be changed one
//! property at a time; the queries say [`Shared::Differs`] where the targets
//! disagree.

use std::sync::Arc;

use aster_slides::{
    CellRange, Fill, FocusPlace, Gradient, GradientKind, PictureFill, PictureMode, Slide, Tile,
};

use super::SlideView;
use super::styling::takes_fill;

/// The most bytes of a picture that is set as a fill (a photograph is far
/// below this; the limit keeps a mistaken pick from filling the memory).
pub const MAX_FILL_PICTURE_BYTES: usize = 32 * 1024 * 1024;

/// What a query about a property of the selection answers.
#[derive(Clone, Debug, PartialEq)]
pub enum Shared<T> {
    /// There is nothing to ask: no shape (or cell) that has the property.
    Nothing,
    /// Every one of them has this.
    Value(T),
    /// They differ.
    Differs,
}

impl<T> Shared<T> {
    /// The value, `None` for nothing and for differing.
    pub fn value(self) -> Option<T> {
        match self {
            Shared::Value(value) => Some(value),
            _ => None,
        }
    }
}

/// What a fill is made of, for the panel that shows its options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillKind {
    None,
    Solid,
    Gradient,
    Picture,
}

/// Why a picture cannot be a fill.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureFillError {
    /// Not a PNG or JPEG that can be read.
    Unreadable,
    /// More than [`MAX_FILL_PICTURE_BYTES`].
    TooLarge,
}

/// The shapes that agree on a value, as an answer.
pub(super) fn shared_of<T: PartialEq>(items: impl Iterator<Item = Option<T>>) -> Shared<T> {
    let mut found: Option<Option<T>> = None;
    for item in items {
        match &found {
            None => found = Some(item),
            Some(first) if *first == item => {}
            Some(_) => return Shared::Differs,
        }
    }
    match found {
        Some(Some(value)) => Shared::Value(value),
        _ => Shared::Nothing,
    }
}

/// Whether the picture is one that can be a fill: PNG or JPEG bytes that
/// decode, not too many.
pub(super) fn check_picture(image: &[u8]) -> Result<(), PictureFillError> {
    if image.len() > MAX_FILL_PICTURE_BYTES {
        return Err(PictureFillError::TooLarge);
    }
    let known = matches!(
        aster_image::sniff(image),
        aster_image::Kind::Png | aster_image::Kind::Jpeg
    );
    if known && aster_image::decode(image, 64).is_ok() {
        Ok(())
    } else {
        Err(PictureFillError::Unreadable)
    }
}

/// A fill that can be set: a gradient made fit, a picture checked.
pub(super) fn checked_fill(fill: &Fill) -> Result<Option<Fill>, PictureFillError> {
    Ok(match fill {
        Fill::Solid(color) => Some(Fill::Solid(*color)),
        Fill::Gradient(gradient) => gradient.sanitised().map(Fill::Gradient),
        Fill::Picture(picture) => {
            check_picture(&picture.image)?;
            let mut picture = picture.clone();
            picture.alpha = if picture.alpha.is_finite() {
                picture.alpha.clamp(0.0, 1.0)
            } else {
                1.0
            };
            if let PictureMode::Tile(tile) = &picture.mode {
                picture.mode = PictureMode::Tile(tile.sanitised());
            }
            Some(Fill::Picture(picture))
        }
    })
}

/// The most stops a gradient may have when only another property of it is
/// changed (a file may have more than the dialog lets a person make).
const KEEP_STOPS: usize = 256;

impl SlideView {
    /// Change the fill of every target that takes one: `change` is given the
    /// fill it has (`None` for none) and answers `Some(new)` to change it
    /// (the inner `None` for no fill) or `None` to leave it. A cell is given
    /// the fill it shows and gets an own fill of its own.
    fn change_fills(&mut self, change: impl Fn(Option<&Fill>) -> Option<Option<Fill>>) -> bool {
        self.commit_preedit();
        let targets = self.styled(takes_fill);
        let ranges = self.cell_ranges();
        if targets.is_empty() && ranges.is_empty() {
            return false;
        }
        self.edit(None, move |slide, _, _| {
            let mut changed = false;
            for (index, range) in &ranges {
                let Some(table) = slide.shapes.get_mut(*index).and_then(|s| s.table.as_mut())
                else {
                    continue;
                };
                for at in super::editing::tables_origins(table, *range) {
                    let Some(old) = table.cell(at).map(|cell| cell.fill.clone()) else {
                        continue;
                    };
                    if let Some(new) = change(old.as_ref()) {
                        let whole = table.widen(CellRange::new(at, at));
                        changed |= table.set_fill(whole, Some(new));
                    }
                }
            }
            for &index in &targets {
                if let Some(shape) = slide.shapes.get_mut(index)
                    && takes_fill(shape)
                    && let Some(new) = change(shape.fill.as_ref())
                    && shape.fill != new
                {
                    shape.fill = new;
                    changed = true;
                }
            }
            changed
        })
    }

    /// The fills of the targets: shapes that take one, then the cells shown.
    fn target_fills(&self) -> Vec<Option<Fill>> {
        let mut out: Vec<Option<Fill>> = self
            .styled(takes_fill)
            .into_iter()
            .filter_map(|index| Some(self.shape_at_index(index)?.fill.clone()))
            .collect();
        for (index, range) in self.cell_ranges() {
            let Some(table) = self
                .shape_at_index(index)
                .and_then(|shape| shape.table.as_ref())
            else {
                continue;
            };
            for at in super::editing::tables_origins(table, range) {
                if let Some(cell) = table.cell(at) {
                    out.push(cell.fill.clone());
                }
            }
        }
        out
    }

    /// What the fills of the targets are made of; [`Shared::Nothing`] when
    /// there is no shape or cell that takes a fill.
    pub fn fill_kind(&self) -> Shared<FillKind> {
        shared_of(self.target_fills().iter().map(|fill| {
            Some(match fill {
                None => FillKind::None,
                Some(Fill::Solid(_)) => FillKind::Solid,
                Some(Fill::Gradient(_)) => FillKind::Gradient,
                Some(Fill::Picture(_)) => FillKind::Picture,
            })
        }))
    }

    // --- Gradients ---

    /// Whether a property of a gradient can be changed: some target has a
    /// gradient. (Setting a whole gradient needs only
    /// [`SlideView::can_set_gradient`].)
    pub fn can_edit_gradient(&self) -> bool {
        self.target_fills()
            .iter()
            .any(|fill| matches!(fill, Some(Fill::Gradient(_))))
    }

    /// The gradient of the targets when they all have the same;
    /// [`Shared::Nothing`] when none has a gradient, [`Shared::Differs`]
    /// when they differ (another gradient, or a fill that is none).
    pub fn fill_gradient(&self) -> Shared<Gradient> {
        let gradients = self.target_fills();
        if gradients
            .iter()
            .all(|fill| !matches!(fill, Some(Fill::Gradient(_))))
        {
            return Shared::Nothing;
        }
        shared_of(gradients.into_iter().map(|fill| match fill {
            Some(Fill::Gradient(gradient)) => Some(gradient),
            _ => None,
        }))
    }

    /// One property of the gradients of the targets, as [`Shared`]; a target
    /// without a gradient is left out of the comparison.
    fn gradient_property<T: PartialEq>(&self, get: impl Fn(&Gradient) -> T) -> Shared<T> {
        shared_of(self.target_fills().iter().filter_map(|fill| match fill {
            Some(Fill::Gradient(gradient)) => Some(Some(get(gradient))),
            _ => None,
        }))
    }

    /// The kind of the gradients.
    pub fn gradient_kind(&self) -> Shared<GradientKind> {
        self.gradient_property(Gradient::kind)
    }

    /// The angle of the linear gradients' direction, degrees clockwise from
    /// left to right (90 is top to bottom). Path gradients keep one too.
    pub fn gradient_angle(&self) -> Shared<f64> {
        self.gradient_property(|gradient| gradient.angle)
    }

    /// The focus of the gradients: the shares of the shape left, above,
    /// right and below it (`a:fillToRect`).
    pub fn gradient_focus(&self) -> Shared<[f32; 4]> {
        self.gradient_property(|gradient| gradient.focus)
    }

    /// Whether the gradients turn with the shape.
    pub fn gradient_rotates_with_shape(&self) -> Shared<bool> {
        self.gradient_property(|gradient| gradient.rotate_with_shape)
    }

    /// Whether the angle of the linear gradients is that of a square,
    /// stretched with the shape (`scaled`).
    pub fn gradient_scaled(&self) -> Shared<bool> {
        self.gradient_property(|gradient| gradient.scaled)
    }

    /// The stops of the gradients (position 0 to 1, colour with its alpha).
    pub fn gradient_stops(&self) -> Shared<Vec<(f32, aster_slides::Rgba)>> {
        self.gradient_property(|gradient| gradient.stops.clone())
    }

    /// Fill the targets with this gradient, of any kind: 2 to
    /// [`aster_slides::fill_set::MAX_STOPS`] stops (more are cut, fewer or a
    /// number that is not one change nothing), positions cut to 0 to 1 and
    /// sorted, the angle taken into 0 to 360, the focus cut to -4 to 4. A
    /// stop's colour keeps a scheme colour of the file where it has the same
    /// colour as before. False where there is no target or they have it
    /// already.
    pub fn set_fill_gradient(&mut self, gradient: &Gradient) -> bool {
        self.commit_preedit();
        let Some(wanted) = gradient.sanitised() else {
            return false;
        };
        let wanted = Fill::Gradient(wanted);
        self.change_fills(move |_| Some(Some(wanted.clone())))
    }

    /// Change a gradient property of the targets that have a gradient.
    fn change_gradients(&mut self, edit: impl Fn(&mut Gradient)) -> bool {
        self.change_fills(|fill| match fill {
            Some(Fill::Gradient(gradient)) => {
                let mut wanted = gradient.clone();
                edit(&mut wanted);
                wanted
                    .sanitised_with(KEEP_STOPS)
                    .map(|wanted| Some(Fill::Gradient(wanted)))
            }
            _ => None,
        })
    }

    /// Make the gradients of the targets of this kind (linear, radial,
    /// rectangular, path). The angle and the focus stay, so changing the
    /// kind and back finds them.
    pub fn set_gradient_kind(&mut self, kind: GradientKind) -> bool {
        self.change_gradients(move |gradient| gradient.path = gradient.clone().with_kind(kind).path)
    }

    /// Give the linear gradients of the targets this direction (degrees
    /// clockwise from left to right; any number, taken into 0 to 360).
    pub fn set_gradient_angle(&mut self, degrees: f64) -> bool {
        if !degrees.is_finite() {
            return false;
        }
        self.change_gradients(move |gradient| gradient.angle = degrees)
    }

    /// Whether the angle of the linear gradients is that of a square.
    pub fn set_gradient_scaled(&mut self, scaled: bool) -> bool {
        self.change_gradients(move |gradient| gradient.scaled = scaled)
    }

    /// Whether the gradients turn with their shapes.
    pub fn set_gradient_rotates_with_shape(&mut self, on: bool) -> bool {
        self.change_gradients(move |gradient| gradient.rotate_with_shape = on)
    }

    /// Put the focus of the path gradients (radial, rectangular, path) at any
    /// four numbers: the shares of the shape left, above, right and below
    /// the focus rectangle (0 to 1 each is usual).
    pub fn set_gradient_focus(&mut self, focus: [f32; 4]) -> bool {
        if focus.iter().any(|share| !share.is_finite()) {
            return false;
        }
        self.change_gradients(move |gradient| gradient.focus = focus)
    }

    /// Put the focus at the centre or a corner.
    pub fn set_gradient_focus_place(&mut self, place: FocusPlace) -> bool {
        self.set_gradient_focus(place.focus())
    }

    /// Give the gradients of the targets these stops (2 to 10; positions cut
    /// to 0 to 1 and sorted; the colours carry their alpha). Their kind,
    /// angle and focus stay. A stop whose colour is the same as one the file
    /// had keeps the file's own colour element (a scheme colour stays one)
    /// when saved; any other becomes an `srgbClr`.
    pub fn set_gradient_stops(&mut self, stops: &[(f32, aster_slides::Rgba)]) -> bool {
        let probe = Gradient::linear(stops.to_vec(), 0.0);
        let Some(fit) = probe.sanitised() else {
            return false;
        };
        self.change_gradients(move |gradient| gradient.stops = fit.stops.clone())
    }

    // --- Pictures ---

    /// The picture fills of the targets, as [`Shared`] of one property of
    /// each.
    fn picture_property<T: PartialEq>(&self, get: impl Fn(&PictureFill) -> T) -> Shared<T> {
        shared_of(self.target_fills().iter().filter_map(|fill| match fill {
            Some(Fill::Picture(picture)) => Some(Some(get(picture))),
            _ => None,
        }))
    }

    /// Whether a property of a picture fill can be changed: some target has
    /// a picture fill.
    pub fn can_edit_fill_picture(&self) -> bool {
        self.target_fills()
            .iter()
            .any(|fill| matches!(fill, Some(Fill::Picture(_))))
    }

    /// How the picture fills of the targets lie on their shapes: stretched
    /// over them (with the shares they are inset by) or tiled.
    pub fn fill_picture_mode(&self) -> Shared<PictureMode> {
        self.picture_property(|picture| picture.mode.clone())
    }

    /// Fill the targets with this picture (the bytes of a PNG or JPEG),
    /// stretched over the shape, opaque; a target that has a picture fill
    /// already keeps its way of lying and its transparency. The same picture
    /// used for several shapes is stored once when saved. Errors say why the
    /// bytes are no picture; `Ok(false)` where there is no target or they
    /// have it already.
    pub fn set_fill_picture(&mut self, image: Arc<[u8]>) -> Result<bool, PictureFillError> {
        self.commit_preedit();
        check_picture(&image)?;
        Ok(self.change_fills(move |old| {
            let wanted = match old {
                Some(Fill::Picture(own)) => PictureFill {
                    image: image.clone(),
                    ..own.clone()
                },
                _ => PictureFill::new(image.clone()),
            };
            Some(Some(Fill::Picture(wanted)))
        }))
    }

    /// Lay the picture fills of the targets as `mode` says: stretched (the
    /// shares of the picture's size the area is inset by, usually 0) or
    /// tiled (offset, scale 0.01 to 100, mirroring, alignment). False where
    /// no target has a picture fill or they lie so already.
    pub fn set_fill_picture_mode(&mut self, mode: PictureMode) -> bool {
        let mode = match mode {
            PictureMode::Tile(tile) => PictureMode::Tile(tile.sanitised()),
            PictureMode::Stretch { insets } => PictureMode::Stretch {
                insets: insets.map(|share| {
                    if share.is_finite() {
                        share.clamp(-10.0, 10.0)
                    } else {
                        0.0
                    }
                }),
            },
        };
        self.change_fills(move |fill| match fill {
            Some(Fill::Picture(picture)) => Some(Some(Fill::Picture(PictureFill {
                mode: mode.clone(),
                ..picture.clone()
            }))),
            _ => None,
        })
    }

    /// Tile the picture fills of the targets (`true`, at their own size: a
    /// scale of 1) or stretch them over their shapes. A fill that is tiled
    /// already keeps its tile when asked to tile.
    pub fn set_fill_picture_tiled(&mut self, tiled: bool) -> bool {
        self.change_fills(move |fill| match fill {
            Some(Fill::Picture(picture)) => {
                let mode = match (&picture.mode, tiled) {
                    (PictureMode::Tile(_), true) | (PictureMode::Stretch { .. }, false) => {
                        return None;
                    }
                    (_, true) => PictureMode::Tile(Tile::default()),
                    (_, false) => PictureMode::default(),
                };
                Some(Some(Fill::Picture(PictureFill {
                    mode,
                    ..picture.clone()
                })))
            }
            _ => None,
        })
    }

    // --- The background ---

    /// Give the selected slides this background: a colour, a gradient of any
    /// kind (made fit as in [`SlideView::set_fill_gradient`]), or a picture
    /// (stretched or tiled). One step. `Ok(false)` where nothing changes or
    /// the fill cannot be drawn (a gradient of fewer than two stops).
    pub fn set_background_fill(&mut self, fill: &Fill) -> Result<bool, PictureFillError> {
        self.commit_preedit();
        let Some(fill) = checked_fill(fill)? else {
            return Ok(false);
        };
        if !self.can_set_background() {
            return Ok(false);
        }
        Ok(self.edit_slides(move |slide, _| set_own_background(slide, &fill)))
    }

    /// [`SlideView::set_background_fill`] for every slide of the
    /// presentation (the masters and layouts keep theirs).
    pub fn set_background_fill_all(&mut self, fill: &Fill) -> Result<bool, PictureFillError> {
        self.commit_preedit();
        let Some(fill) = checked_fill(fill)? else {
            return Ok(false);
        };
        if !self.can_set_background() {
            return Ok(false);
        }
        Ok(self.edit_deck(move |slides, _| {
            let mut any = false;
            for slide in slides.iter_mut() {
                any |= set_own_background(slide, &fill);
            }
            any
        }))
    }
}

/// The slide with a background of its own of this fill.
fn set_own_background(slide: &mut Slide, fill: &Fill) -> bool {
    if slide.background_own && slide.background.as_ref() == Some(fill) {
        return false;
    }
    slide.background_own = true;
    slide.background = Some(fill.clone());
    true
}
