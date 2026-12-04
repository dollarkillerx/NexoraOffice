//! What a person can set on a fill and a shadow: the kinds of gradient and
//! the places of their focus, limits that make a value fit to be set, and the
//! shadows PowerPoint lists as presets. The model of fills is in [`crate::fill`].

use crate::Rgba;
use crate::fill::{Gradient, GradientPath, Shadow, Tile};

/// The most stops a gradient has that PowerPoint's own dialog lets a person
/// make.
pub const MAX_STOPS: usize = 10;

/// The kinds of gradient PowerPoint offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GradientKind {
    /// Along an angle.
    Linear,
    /// Ellipses out from the focus (`path="circle"`).
    Radial,
    /// Nested rectangles out from the focus (`path="rect"`).
    Rectangular,
    /// Copies of the outline (`path="shape"`).
    Path,
}

/// The five places PowerPoint offers for the focus of a path gradient.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusPlace {
    Center,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl FocusPlace {
    /// Every place, in the order of PowerPoint's menu.
    pub const ALL: [FocusPlace; 5] = [
        FocusPlace::Center,
        FocusPlace::TopLeft,
        FocusPlace::TopRight,
        FocusPlace::BottomLeft,
        FocusPlace::BottomRight,
    ];

    /// The focus rectangle (`a:fillToRect`: shares left, above, right and
    /// below) of the place.
    pub fn focus(self) -> [f32; 4] {
        match self {
            FocusPlace::Center => [0.5, 0.5, 0.5, 0.5],
            FocusPlace::TopLeft => [0.0, 0.0, 1.0, 1.0],
            FocusPlace::TopRight => [1.0, 0.0, 0.0, 1.0],
            FocusPlace::BottomLeft => [0.0, 1.0, 1.0, 0.0],
            FocusPlace::BottomRight => [1.0, 1.0, 0.0, 0.0],
        }
    }

    /// The place a focus is (within a hundredth), `None` for another.
    pub fn of(focus: [f32; 4]) -> Option<FocusPlace> {
        FocusPlace::ALL.into_iter().find(|place| {
            place
                .focus()
                .iter()
                .zip(focus)
                .all(|(a, b)| (a - b).abs() < 0.01)
        })
    }
}

impl Gradient {
    /// Which kind of gradient this is.
    pub fn kind(&self) -> GradientKind {
        match self.path {
            None => GradientKind::Linear,
            Some(GradientPath::Circle) => GradientKind::Radial,
            Some(GradientPath::Rect) => GradientKind::Rectangular,
            Some(GradientPath::Shape) => GradientKind::Path,
        }
    }

    /// The same gradient of another kind. The angle and the focus stay in
    /// it, so that going back to a kind finds them as they were.
    pub fn with_kind(mut self, kind: GradientKind) -> Gradient {
        self.path = match kind {
            GradientKind::Linear => None,
            GradientKind::Radial => Some(GradientPath::Circle),
            GradientKind::Rectangular => Some(GradientPath::Rect),
            GradientKind::Path => Some(GradientPath::Shape),
        };
        self
    }

    /// The gradient made fit to be set: two to [`MAX_STOPS`] stops with
    /// positions in 0 to 1, in order of position (stops at the same place
    /// keep their order), an angle in `[0, 360)`, a focus of numbers in
    /// -4 to 4. `None` for fewer than two stops with a position that is a
    /// number, or an angle or focus that is not one.
    pub fn sanitised(&self) -> Option<Gradient> {
        self.sanitised_with(MAX_STOPS)
    }

    /// [`Gradient::sanitised`] with another most number of stops: a command
    /// that changes the angle of a gradient a file made with more stops than
    /// PowerPoint's dialog allows must not cut them.
    pub fn sanitised_with(&self, most: usize) -> Option<Gradient> {
        if !self.angle.is_finite() || self.focus.iter().any(|share| !share.is_finite()) {
            return None;
        }
        let mut stops: Vec<(f32, Rgba)> = self
            .stops
            .iter()
            .filter(|(position, _)| position.is_finite())
            .map(|(position, color)| (position.clamp(0.0, 1.0), *color))
            .take(most)
            .collect();
        if stops.len() < 2 {
            return None;
        }
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        Some(Gradient {
            stops,
            angle: whole_turn(self.angle),
            path: self.path,
            scaled: self.scaled,
            rotate_with_shape: self.rotate_with_shape,
            focus: self.focus.map(|share| share.clamp(-4.0, 4.0)),
        })
    }
}

/// Degrees in `[0, 360)`, to the 60000th the file keeps.
fn whole_turn(degrees: f64) -> f64 {
    let turned = degrees.rem_euclid(360.0);
    let rounded = (turned * 60_000.0).round() / 60_000.0;
    if rounded >= 360.0 { 0.0 } else { rounded }
}

/// The furthest a tile may be moved, EMU (a hundred metres).
const MAX_OFFSET: i64 = 3_600_000_000;

impl Tile {
    /// This tile with its scale in the range the reader keeps (0.01 to
    /// 100), offsets that are not absurd, and an alignment between 0 and 1.
    pub fn sanitised(&self) -> Tile {
        let scale = |s: f64| {
            if s.is_finite() {
                s.clamp(0.01, 100.0)
            } else {
                1.0
            }
        };
        Tile {
            offset: (
                self.offset.0.clamp(-MAX_OFFSET, MAX_OFFSET),
                self.offset.1.clamp(-MAX_OFFSET, MAX_OFFSET),
            ),
            scale: (scale(self.scale.0), scale(self.scale.1)),
            flip: self.flip,
            align: (self.align.0.clamp(0.0, 1.0), self.align.1.clamp(0.0, 1.0)),
        }
    }
}

/// The most blur of a shadow a person can set, EMU (100 points).
pub const MAX_SHADOW_BLUR: i64 = 1_270_000;
/// The furthest a shadow can be from its shape, EMU (200 points).
pub const MAX_SHADOW_DISTANCE: i64 = 2_540_000;

impl Shadow {
    /// This shadow with blur and distance in the range PowerPoint's dialog
    /// takes, and a direction in `[0, 360)`; `None` for a direction that is
    /// not a number.
    pub fn sanitised(&self) -> Option<Shadow> {
        if !self.direction.is_finite() {
            return None;
        }
        Some(Shadow {
            blur: self.blur.clamp(0, MAX_SHADOW_BLUR),
            distance: self.distance.clamp(0, MAX_SHADOW_DISTANCE),
            direction: whole_turn(self.direction),
            ..*self
        })
    }
}

/// The outer shadows PowerPoint lists under "Shadow": the shadow falls to
/// one of the eight sides, or all round.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShadowPreset {
    BottomRight,
    Bottom,
    BottomLeft,
    Right,
    Center,
    Left,
    TopRight,
    Top,
    TopLeft,
}

impl ShadowPreset {
    /// Every preset, in the order of PowerPoint's menu (rows of three).
    pub const ALL: [ShadowPreset; 9] = [
        ShadowPreset::BottomRight,
        ShadowPreset::Bottom,
        ShadowPreset::BottomLeft,
        ShadowPreset::Right,
        ShadowPreset::Center,
        ShadowPreset::Left,
        ShadowPreset::TopRight,
        ShadowPreset::Top,
        ShadowPreset::TopLeft,
    ];

    /// The shadow: black at 40 % opacity, 4 points of blur and 3 points
    /// away as PowerPoint writes them (all round, a blur of 8 points and no
    /// distance), not turning with the shape.
    pub fn shadow(self) -> Shadow {
        let direction = match self {
            ShadowPreset::BottomRight => 45.0,
            ShadowPreset::Bottom => 90.0,
            ShadowPreset::BottomLeft => 135.0,
            ShadowPreset::Right | ShadowPreset::Center => 0.0,
            ShadowPreset::Left => 180.0,
            ShadowPreset::TopRight => 315.0,
            ShadowPreset::Top => 270.0,
            ShadowPreset::TopLeft => 225.0,
        };
        let (blur, distance) = if self == ShadowPreset::Center {
            (101_600, 0)
        } else {
            (50_800, 38_100)
        };
        Shadow {
            color: [0, 0, 0, 102],
            blur,
            distance,
            direction,
            rotate_with_shape: false,
        }
    }

    /// The preset a shadow is (colour, blur, distance and direction exactly
    /// as the preset has them); `None` for any other.
    pub fn of(shadow: &Shadow) -> Option<ShadowPreset> {
        ShadowPreset::ALL.into_iter().find(|preset| {
            let own = preset.shadow();
            own.color == shadow.color
                && own.blur == shadow.blur
                && own.distance == shadow.distance
                && (own.direction - shadow.direction.rem_euclid(360.0)).abs() < 0.01
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two() -> Vec<(f32, Rgba)> {
        vec![(0.0, [1, 2, 3, 255]), (1.0, [4, 5, 6, 255])]
    }

    #[test]
    fn a_gradient_is_made_fit_to_be_set() {
        let mut gradient = Gradient::linear(two(), 450.0);
        gradient.stops.push((1.5, [7, 7, 7, 255]));
        gradient.stops.push((f32::NAN, [8, 8, 8, 255]));
        gradient.stops.insert(0, (-1.0, [9, 9, 9, 255]));
        let fit = gradient.sanitised().unwrap();
        assert_eq!(fit.angle, 90.0);
        assert_eq!(fit.stops.len(), 4);
        assert!(fit.stops.windows(2).all(|w| w[0].0 <= w[1].0));
        assert!(fit.stops.iter().all(|(p, _)| (0.0..=1.0).contains(p)));
        // The two at 0 keep the order they came in.
        assert_eq!(fit.stops[0].1, [9, 9, 9, 255]);
        assert_eq!(fit.stops[1].1, [1, 2, 3, 255]);

        assert!(
            Gradient::linear(two()[..1].to_vec(), 0.0)
                .sanitised()
                .is_none()
        );
        assert!(Gradient::linear(two(), f64::NAN).sanitised().is_none());
        let many = vec![(0.5, [0; 4]); 40];
        assert_eq!(
            Gradient::linear(many, 0.0).sanitised().unwrap().stops.len(),
            MAX_STOPS
        );
        let mut far = Gradient::linear(two(), 0.0);
        far.focus = [9.0, -9.0, 0.5, 0.5];
        assert_eq!(far.sanitised().unwrap().focus, [4.0, -4.0, 0.5, 0.5]);
        far.focus[0] = f32::INFINITY;
        assert!(far.sanitised().is_none());
    }

    #[test]
    fn the_kind_changes_and_the_rest_stays() {
        let mut gradient = Gradient::linear(two(), 30.0);
        gradient.focus = FocusPlace::TopLeft.focus();
        assert_eq!(gradient.kind(), GradientKind::Linear);
        let radial = gradient.with_kind(GradientKind::Radial);
        assert_eq!(radial.kind(), GradientKind::Radial);
        assert_eq!(radial.angle, 30.0);
        assert_eq!(FocusPlace::of(radial.focus), Some(FocusPlace::TopLeft));
        assert_eq!(
            radial.with_kind(GradientKind::Path).kind(),
            GradientKind::Path
        );
        assert_eq!(
            Gradient::default()
                .with_kind(GradientKind::Rectangular)
                .kind(),
            GradientKind::Rectangular
        );
    }

    #[test]
    fn the_places_of_the_focus_are_named() {
        for place in FocusPlace::ALL {
            assert_eq!(FocusPlace::of(place.focus()), Some(place));
        }
        assert_eq!(FocusPlace::of([0.2, 0.5, 0.5, 0.5]), None);
        // The corner is where the focus point is.
        let mut gradient = Gradient::linear(two(), 0.0);
        gradient.focus = FocusPlace::BottomRight.focus();
        assert_eq!(gradient.focus_point(), (1.0, 1.0));
    }

    #[test]
    fn a_shadow_is_made_fit_and_the_presets_are_found_again() {
        let wild = Shadow {
            color: [0, 0, 0, 255],
            blur: i64::MAX,
            distance: -5,
            direction: -90.0,
            rotate_with_shape: true,
        };
        let fit = wild.sanitised().unwrap();
        assert_eq!(fit.blur, MAX_SHADOW_BLUR);
        assert_eq!(fit.distance, 0);
        assert_eq!(fit.direction, 270.0);
        assert!(
            Shadow {
                direction: f64::NAN,
                ..wild
            }
            .sanitised()
            .is_none()
        );
        for preset in ShadowPreset::ALL {
            assert_eq!(ShadowPreset::of(&preset.shadow()), Some(preset));
        }
        assert_eq!(ShadowPreset::of(&wild), None);
        // Bottom right falls down and to the right.
        assert_eq!(ShadowPreset::BottomRight.shadow().direction, 45.0);
    }

    #[test]
    fn a_tile_keeps_to_the_range_the_reader_keeps() {
        let tile = Tile {
            offset: (i64::MAX, i64::MIN),
            scale: (0.0, f64::NAN),
            flip: (true, false),
            align: (2.0, -1.0),
        }
        .sanitised();
        assert_eq!(tile.scale, (0.01, 1.0));
        assert_eq!(tile.align, (1.0, 0.0));
        assert!(tile.offset.0 > 0 && tile.offset.1 < 0);
    }
}
