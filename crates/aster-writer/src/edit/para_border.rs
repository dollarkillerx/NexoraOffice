//! Paragraph borders and shading: what the paragraphs of a range have of
//! them, and one command that sets any of them.
//!
//! A paragraph has up to four sides (left, top, right, bottom), the
//! "between" border that is drawn between two neighbours with the same
//! borders, and a shading colour. [`border_state`] says, for each of the five
//! lines and for the shading, whether the paragraphs of the range have none,
//! all the same line, or differ ([`ParaSideState::Mixed`]). [`set_borders`] gives
//! the paragraphs of the range the parts of a [`ParaBorderPatch`] that are set,
//! as one edit; a width or distance out of range is refused and nothing
//! changes.
//!
//! The styles offered are [`ParaLineStyle`]: single, double, dotted, dashed and
//! thick. The model keeps them as [`BorderStyle`]; a border read from a file
//! in a style that is not offered is reported as the nearest one (dot-dash
//! as dashed, wave as single, every other decorative or heavy one as thick)
//! and keeps its own style until the user sets it. A thick border is drawn
//! as one line of the width it has, like the decorative ones.
//!
//! Lengths are in points: widths 0.25 to 6, the distance from the text 0 to
//! 31 (Word's limits).

use super::{Document, Pos};
use crate::{Border, BorderStyle, ParaProps, Rgba};

/// The least and the most a border's line is wide, in points.
pub const MIN_WIDTH: f32 = 0.25;
pub const MAX_WIDTH: f32 = 6.0;
/// The most a border keeps from the text, in points.
pub const MAX_DISTANCE: f32 = 31.0;

/// The line styles the paragraph borders offer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ParaLineStyle {
    #[default]
    Single,
    Double,
    Dotted,
    Dashed,
    Thick,
}

impl ParaLineStyle {
    /// Every style offered, in the order a list shows them.
    pub const ALL: [ParaLineStyle; 5] = [
        ParaLineStyle::Single,
        ParaLineStyle::Double,
        ParaLineStyle::Dotted,
        ParaLineStyle::Dashed,
        ParaLineStyle::Thick,
    ];

    /// The style as the model keeps it.
    pub fn model(self) -> BorderStyle {
        match self {
            ParaLineStyle::Single => BorderStyle::Single,
            ParaLineStyle::Double => BorderStyle::Double,
            ParaLineStyle::Dotted => BorderStyle::Dotted,
            ParaLineStyle::Dashed => BorderStyle::Dashed,
            ParaLineStyle::Thick => BorderStyle::Other,
        }
    }

    /// The nearest style that is offered for a model style.
    pub fn of(style: BorderStyle) -> ParaLineStyle {
        match style {
            BorderStyle::Single | BorderStyle::Wave => ParaLineStyle::Single,
            BorderStyle::Double => ParaLineStyle::Double,
            BorderStyle::Dotted => ParaLineStyle::Dotted,
            BorderStyle::Dashed | BorderStyle::DotDash => ParaLineStyle::Dashed,
            BorderStyle::Other => ParaLineStyle::Thick,
        }
    }
}

/// One border line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParaLine {
    pub style: ParaLineStyle,
    /// Points, [`MIN_WIDTH`] to [`MAX_WIDTH`].
    pub width: f32,
    /// `None` for automatic (the text colour).
    pub color: Option<Rgba>,
    /// From the text, points, 0 to [`MAX_DISTANCE`].
    pub distance: f32,
}

impl Default for ParaLine {
    fn default() -> Self {
        ParaLine {
            style: ParaLineStyle::Single,
            width: 0.5,
            color: None,
            distance: 1.0,
        }
    }
}

impl ParaLine {
    fn of(b: &Border) -> ParaLine {
        ParaLine {
            style: ParaLineStyle::of(b.style),
            width: b.width,
            color: b.color,
            distance: b.space,
        }
    }

    fn model(&self) -> Border {
        Border {
            style: self.style.model(),
            width: self.width,
            color: self.color,
            space: self.distance,
        }
    }
}

/// The five lines of a paragraph box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParaSide {
    Left,
    Top,
    Right,
    Bottom,
    /// Between two neighbours that have the same borders.
    Between,
}

impl ParaSide {
    /// All five, in the order of [`ParaBorderState::sides`].
    pub const ALL: [ParaSide; 5] = [
        ParaSide::Left,
        ParaSide::Top,
        ParaSide::Right,
        ParaSide::Bottom,
        ParaSide::Between,
    ];

    fn at(self) -> usize {
        match self {
            ParaSide::Left => 0,
            ParaSide::Top => 1,
            ParaSide::Right => 2,
            ParaSide::Bottom => 3,
            ParaSide::Between => 4,
        }
    }
}

/// What the paragraphs of a range have of one line.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum ParaSideState {
    /// No paragraph (a range without a paragraph).
    #[default]
    Mixed,
    /// None of the paragraphs has it.
    None,
    /// All have this line.
    Line(ParaLine),
}

/// What the paragraphs of a range have of the shading.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum ParaShadingState {
    #[default]
    Mixed,
    None,
    Color(Rgba),
}

/// Borders and shading of the paragraphs of a range.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct ParaBorderState {
    /// Left, top, right, bottom, between (see [`ParaSide::ALL`]).
    pub sides: [ParaSideState; 5],
    pub shading: ParaShadingState,
}

impl ParaBorderState {
    pub fn side(&self, side: ParaSide) -> ParaSideState {
        self.sides[side.at()]
    }
}

/// What to set. `None` leaves a part as it is; for a line `Some(None)`
/// takes the border off and `Some(Some(line))` sets it; for the shading
/// `Some(None)` takes it off.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct ParaBorderPatch {
    pub left: Option<Option<ParaLine>>,
    pub top: Option<Option<ParaLine>>,
    pub right: Option<Option<ParaLine>>,
    pub bottom: Option<Option<ParaLine>>,
    pub between: Option<Option<ParaLine>>,
    pub shading: Option<Option<Rgba>>,
}

impl ParaBorderPatch {
    /// The same line, or none, on all four outer sides (a box). The "between"
    /// line and the shading are left alone.
    pub fn boxed(line: Option<ParaLine>) -> ParaBorderPatch {
        ParaBorderPatch {
            left: Some(line),
            top: Some(line),
            right: Some(line),
            bottom: Some(line),
            ..ParaBorderPatch::default()
        }
    }

    fn lines(&self) -> [(ParaSide, Option<Option<ParaLine>>); 5] {
        [
            (ParaSide::Left, self.left),
            (ParaSide::Top, self.top),
            (ParaSide::Right, self.right),
            (ParaSide::Bottom, self.bottom),
            (ParaSide::Between, self.between),
        ]
    }
}

/// Why a patch was refused: the line, and which of its numbers is out of
/// range (or not a number).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParaBorderError {
    Width(ParaSide),
    Distance(ParaSide),
}

/// Whether every line given is within the limits.
pub fn validate(patch: &ParaBorderPatch) -> Result<(), ParaBorderError> {
    for (side, line) in patch.lines() {
        if let Some(Some(l)) = line {
            if !(MIN_WIDTH..=MAX_WIDTH).contains(&l.width) {
                return Err(ParaBorderError::Width(side));
            }
            if !(0.0..=MAX_DISTANCE).contains(&l.distance) {
                return Err(ParaBorderError::Distance(side));
            }
        }
    }
    Ok(())
}

fn put(props: &mut ParaProps, patch: &ParaBorderPatch) {
    let line = |l: Option<ParaLine>| l.map(|l| l.model());
    if let Some(v) = patch.left {
        props.borders[0] = line(v);
    }
    if let Some(v) = patch.top {
        props.borders[1] = line(v);
    }
    if let Some(v) = patch.right {
        props.borders[2] = line(v);
    }
    if let Some(v) = patch.bottom {
        props.borders[3] = line(v);
    }
    if let Some(v) = patch.between {
        props.border_between = line(v);
    }
    if let Some(v) = patch.shading {
        props.shading = v;
    }
}

/// Give every paragraph the range touches the parts of `patch` that are set.
/// Returns whether anything changed; `Err` and no change
/// when a number is out of range. Paragraphs that already have it stay
/// shared.
pub fn set_borders(
    doc: &mut Document,
    from: &Pos,
    to: &Pos,
    patch: &ParaBorderPatch,
) -> Result<bool, ParaBorderError> {
    validate(patch)?;
    let mut changed = false;
    super::for_paragraphs(
        doc,
        from,
        to,
        |p| {
            put(&mut p.props, patch);
            changed = true;
        },
        |p| {
            let mut after = p.props.clone();
            put(&mut after, patch);
            after != p.props
        },
    );
    Ok(changed)
}

fn same<T: PartialEq + Copy>(was: Option<T>, now: T) -> Option<T> {
    was.filter(|w| *w == now)
}

/// What the paragraphs from `from` to `to` (in one story) have; every part
/// [`ParaSideState::Mixed`] / [`ParaShadingState::Mixed`] for a range with no
/// paragraph, and where the paragraphs differ.
pub fn border_state(doc: &Document, from: &Pos, to: &Pos) -> ParaBorderState {
    let (from, to) = if from <= to { (from, to) } else { (to, from) };
    if from.path.story != to.path.story {
        return ParaBorderState::default();
    }
    let mut state: Option<[Option<ParaSideState>; 5]> = None;
    let mut shading: Option<Option<ParaShadingState>> = None;
    for (path, p) in doc.paragraphs_in(from.path.story) {
        if path < from.path || path > to.path {
            continue;
        }
        let now = |b: &Option<Border>| match b {
            Some(b) => ParaSideState::Line(ParaLine::of(b)),
            None => ParaSideState::None,
        };
        let sides = [
            now(&p.props.borders[0]),
            now(&p.props.borders[1]),
            now(&p.props.borders[2]),
            now(&p.props.borders[3]),
            now(&p.props.border_between),
        ];
        let shade = match p.props.shading {
            Some(c) => ParaShadingState::Color(c),
            None => ParaShadingState::None,
        };
        state = Some(match state {
            None => sides.map(Some),
            Some(was) => {
                let mut out = was;
                for (o, s) in out.iter_mut().zip(sides) {
                    *o = same(*o, s);
                }
                out
            }
        });
        shading = Some(match shading {
            None => Some(shade),
            Some(was) => same(was, shade),
        });
    }
    let Some(sides) = state else {
        return ParaBorderState::default();
    };
    ParaBorderState {
        sides: sides.map(|s| s.unwrap_or_default()),
        shading: shading.flatten().unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Block, Paragraph, Path, Run, RunLook, Story};

    fn doc(n: usize) -> Document {
        Document {
            body: Story {
                blocks: (0..n)
                    .map(|i| {
                        Block::paragraph(Paragraph {
                            runs: vec![Run::text(format!("p{i}"), RunLook::default())],
                            ..Paragraph::default()
                        })
                    })
                    .collect(),
                part: None,
            },
            ..Document::default()
        }
    }

    fn at(block: usize) -> Pos {
        Pos::new(Path::body(block), 0)
    }

    fn red(style: ParaLineStyle) -> ParaLine {
        ParaLine {
            style,
            width: 1.5,
            color: Some([255, 0, 0, 255]),
            distance: 4.0,
        }
    }

    #[test]
    fn a_box_and_a_shading_are_set_and_asked_back() {
        let mut d = doc(3);
        let patch = ParaBorderPatch {
            shading: Some(Some([200, 200, 255, 255])),
            ..ParaBorderPatch::boxed(Some(red(ParaLineStyle::Double)))
        };
        assert_eq!(set_borders(&mut d, &at(0), &at(0), &patch), Ok(true));
        let one = border_state(&d, &at(0), &at(0));
        for side in [
            ParaSide::Left,
            ParaSide::Top,
            ParaSide::Right,
            ParaSide::Bottom,
        ] {
            assert_eq!(
                one.side(side),
                ParaSideState::Line(red(ParaLineStyle::Double))
            );
        }
        assert_eq!(one.side(ParaSide::Between), ParaSideState::None);
        assert_eq!(one.shading, ParaShadingState::Color([200, 200, 255, 255]));
        // The model got a double border with the width and the distance.
        let b = d.paragraph(&at(0).path).unwrap().props.borders[1].unwrap();
        assert_eq!(b.style, BorderStyle::Double);
        assert_eq!((b.width, b.space), (1.5, 4.0));
        // Setting the same again changes nothing.
        assert_eq!(set_borders(&mut d, &at(0), &at(0), &patch), Ok(false));
    }

    #[test]
    fn paragraphs_that_differ_are_mixed_per_part() {
        let mut d = doc(3);
        set_borders(
            &mut d,
            &at(0),
            &at(1),
            &ParaBorderPatch {
                bottom: Some(Some(red(ParaLineStyle::Dashed))),
                shading: Some(Some([1, 2, 3, 255])),
                ..ParaBorderPatch::default()
            },
        )
        .unwrap();
        set_borders(
            &mut d,
            &at(1),
            &at(1),
            &ParaBorderPatch {
                top: Some(Some(red(ParaLineStyle::Dotted))),
                shading: Some(None),
                ..ParaBorderPatch::default()
            },
        )
        .unwrap();
        let all = border_state(&d, &at(2), &at(0));
        assert_eq!(
            all.side(ParaSide::Bottom),
            ParaSideState::Mixed,
            "the third has none"
        );
        let two = border_state(&d, &at(0), &at(1));
        assert_eq!(
            two.side(ParaSide::Bottom),
            ParaSideState::Line(red(ParaLineStyle::Dashed))
        );
        assert_eq!(two.side(ParaSide::Top), ParaSideState::Mixed);
        assert_eq!(two.side(ParaSide::Left), ParaSideState::None);
        assert_eq!(two.shading, ParaShadingState::Mixed);
        // An empty range of paragraphs of another story is all mixed.
        assert_eq!(
            border_state(&d, &at(0), &Pos::new(Path::body(0), 0)).side(ParaSide::Left),
            ParaSideState::None
        );
    }

    #[test]
    fn a_line_is_taken_off_and_a_between_line_is_set() {
        let mut d = doc(2);
        set_borders(
            &mut d,
            &at(0),
            &at(1),
            &ParaBorderPatch {
                between: Some(Some(ParaLine::default())),
                ..ParaBorderPatch::boxed(Some(ParaLine::default()))
            },
        )
        .unwrap();
        assert!(
            d.paragraph(&at(1).path)
                .unwrap()
                .props
                .border_between
                .is_some()
        );
        set_borders(
            &mut d,
            &at(0),
            &at(1),
            &ParaBorderPatch {
                top: Some(None),
                between: Some(None),
                ..ParaBorderPatch::default()
            },
        )
        .unwrap();
        let s = border_state(&d, &at(0), &at(1));
        assert_eq!(s.side(ParaSide::Top), ParaSideState::None);
        assert_eq!(s.side(ParaSide::Between), ParaSideState::None);
        assert_eq!(
            s.side(ParaSide::Left),
            ParaSideState::Line(ParaLine::default())
        );
    }

    #[test]
    fn numbers_out_of_range_are_refused_naming_the_line() {
        let mut d = doc(1);
        let before = d.clone();
        let with = |width: f32, distance: f32| ParaLine {
            width,
            distance,
            ..ParaLine::default()
        };
        let top = |l| ParaBorderPatch {
            top: Some(Some(l)),
            ..ParaBorderPatch::default()
        };
        let mut try_it = |patch: ParaBorderPatch| set_borders(&mut d, &at(0), &at(0), &patch);
        assert_eq!(
            try_it(top(with(0.1, 1.0))),
            Err(ParaBorderError::Width(ParaSide::Top))
        );
        assert_eq!(
            try_it(top(with(6.5, 1.0))),
            Err(ParaBorderError::Width(ParaSide::Top))
        );
        assert_eq!(
            try_it(top(with(f32::NAN, 1.0))),
            Err(ParaBorderError::Width(ParaSide::Top))
        );
        assert_eq!(
            try_it(top(with(1.0, 32.0))),
            Err(ParaBorderError::Distance(ParaSide::Top))
        );
        assert_eq!(
            try_it(top(with(1.0, -1.0))),
            Err(ParaBorderError::Distance(ParaSide::Top))
        );
        assert_eq!(try_it(top(with(0.25, 0.0))), Ok(true));
        assert_eq!(try_it(top(with(6.0, 31.0))), Ok(true));
        assert_eq!(try_it(top(with(6.0, 31.0))), Ok(false));
        // A good line beside a bad one: nothing is set.
        let mut d2 = before.clone();
        let both = ParaBorderPatch {
            left: Some(Some(ParaLine::default())),
            between: Some(Some(with(9.0, 0.0))),
            ..ParaBorderPatch::default()
        };
        assert_eq!(
            set_borders(&mut d2, &at(0), &at(0), &both),
            Err(ParaBorderError::Width(ParaSide::Between))
        );
        assert_eq!(d2, before);
    }

    #[test]
    fn styles_not_offered_are_shown_as_the_nearest_and_kept() {
        let mut d = doc(1);
        d.paragraph_mut(&at(0).path).unwrap().props.borders[2] = Some(Border {
            style: BorderStyle::DotDash,
            width: 1.0,
            color: None,
            space: 2.0,
        });
        let s = border_state(&d, &at(0), &at(0));
        let ParaSideState::Line(l) = s.side(ParaSide::Right) else {
            panic!("a line");
        };
        assert_eq!(l.style, ParaLineStyle::Dashed);
        // Another side set leaves the dot-dash border alone.
        set_borders(
            &mut d,
            &at(0),
            &at(0),
            &ParaBorderPatch {
                left: Some(Some(ParaLine::default())),
                ..ParaBorderPatch::default()
            },
        )
        .unwrap();
        assert_eq!(
            d.paragraph(&at(0).path).unwrap().props.borders[2]
                .unwrap()
                .style,
            BorderStyle::DotDash
        );
        for style in ParaLineStyle::ALL {
            assert_eq!(ParaLineStyle::of(style.model()), style);
        }
    }

    #[test]
    fn what_is_already_so_stays_shared() {
        let mut d = doc(2);
        let before = d.clone();
        let none = ParaBorderPatch {
            top: Some(None),
            shading: Some(None),
            ..ParaBorderPatch::default()
        };
        assert_eq!(set_borders(&mut d, &at(0), &at(1), &none), Ok(false));
        assert!(d.body.blocks[0].is(&before.body.blocks[0]));
    }
}
