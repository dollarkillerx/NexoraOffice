//! Text whose lines run down the page: the geometry of the turn, drawing
//! the characters that stand upright, and the keys that follow the screen.
//!
//! Every body is laid out in "text space": lines run to the right and stack
//! downwards (see `flow`). A direction maps text space onto the page by a
//! linear map `T` about the middle of the text rectangle:
//!
//! | direction                           | `T`                         | lines run | lines stack      |
//! |-------------------------------------|-----------------------------|-----------|------------------|
//! | `horz`                              | identity                    | right     | down             |
//! | `vert`, `eaVert`, `wordArtVertRtl`  | a quarter turn clockwise    | down      | right to left    |
//! | `vert270`                           | a quarter turn anticlockwise| up        | left to right    |
//! | `wordArtVert`, `mongolianVert`      | a reflection in the diagonal| down      | left to right    |
//!
//! The page's top side is therefore the start of the lines in all of them,
//! and `anchor` t, ctr, b of the body moves the block across: to the right,
//! middle, left for `vert`, `eaVert` and `wordArtVertRtl`; to the left,
//! middle, right for `vert270`, `wordArtVert` and `mongolianVert` (the
//! standard describes `vert` with the first line at the right).
//!
//! Insets stay on the sides of the shape they name (left is the left side
//! whatever way the text runs): `local_insets` maps them to text space.
//!
//! A character that must stand upright, or lie otherwise than the line
//! does, is drawn turned about the middle of its box by `G = T^-1 D`, `D`
//! being the orientation it should have on the page (identity upright, a
//! quarter turn clockwise on its side). Which characters are upright:
//! `eaVert` and `mongolianVert`: Han, kana, hangul and the full-width forms
//! (`aster_text::class::is_upright`; the brackets, dashes and long vowel
//! marks are not, their vertical forms are the turned horizontal ones), the
//! rest lies on its side; `wordArtVert` and its Rtl form: all. No font's
//! vertical alternates (`vert` and `vrt2`) are used: the shaping layer does
//! not give them. Commas and full stops of East Asian text are moved into
//! the top right of their box, as the Writer does.

use aster_slides::TextDirection;
use aster_text::{DrawRun, Paragraph};
use vello_cpu::kurbo::Affine;
use vello_cpu::{Glyph, RenderContext, Resources};

use super::color;
use crate::glyphs::{self, Face};

/// The linear part of a map of the plane as `[a, b, c, d]` of kurbo's
/// `Affine`: `x' = a x + c y`, `y' = b x + d y`.
pub(super) type Linear = [f64; 4];

pub(super) const IDENTITY: Linear = [1.0, 0.0, 0.0, 1.0];
/// A quarter turn clockwise (y grows downwards).
const CLOCKWISE: Linear = [0.0, 1.0, -1.0, 0.0];
const COUNTER: Linear = [0.0, -1.0, 1.0, 0.0];
const DIAGONAL: Linear = [0.0, 1.0, 1.0, 0.0];

/// The map of text space to the page for a direction.
pub(super) fn linear(direction: TextDirection) -> Linear {
    match direction {
        TextDirection::Horizontal => IDENTITY,
        TextDirection::Down | TextDirection::EastAsian | TextDirection::StackedRtl => CLOCKWISE,
        TextDirection::Up => COUNTER,
        TextDirection::Stacked | TextDirection::Mongolian => DIAGONAL,
    }
}

fn apply(m: Linear, p: (f64, f64)) -> (f64, f64) {
    (m[0] * p.0 + m[2] * p.1, m[1] * p.0 + m[3] * p.1)
}

/// The map of text space to the page of a shape that may be flipped upside
/// down, which turns its text half a turn (a flip does not mirror text).
pub(super) fn linear_with_flip(direction: TextDirection, flip_v: bool) -> Linear {
    let map = linear(direction);
    if flip_v {
        multiply([-1.0, 0.0, 0.0, -1.0], map)
    } else {
        map
    }
}

fn multiply(m: Linear, n: Linear) -> Linear {
    // (m after n): matrix [[a, c], [b, d]].
    [
        m[0] * n[0] + m[2] * n[1],
        m[1] * n[0] + m[3] * n[1],
        m[0] * n[2] + m[2] * n[3],
        m[1] * n[2] + m[3] * n[3],
    ]
}

fn inverse(m: Linear) -> Linear {
    let det = m[0] * m[3] - m[1] * m[2];
    if det.abs() < 1e-12 {
        return IDENTITY;
    }
    [m[3] / det, -m[1] / det, -m[2] / det, m[0] / det]
}

/// `linear` about a point, as an affine map.
pub(super) fn about(centre: (f64, f64), map: Linear) -> Affine {
    Affine::translate(centre)
        * Affine::new([map[0], map[1], map[2], map[3], 0.0, 0.0])
        * Affine::translate((-centre.0, -centre.1))
}

/// The turn of a body's text space about the middle of its rectangle.
pub(super) fn turn(direction: TextDirection, centre: (f64, f64)) -> Affine {
    about(centre, linear(direction))
}

/// The insets of a shape or cell, in the order of the page (left, top,
/// right, bottom), as text space has them: the side of the shape the
/// start of the lines is on is the left of text space.
pub(super) fn local_insets<T: Copy>(direction: TextDirection, page: [T; 4]) -> [T; 4] {
    let [l, t, r, b] = page;
    match direction {
        TextDirection::Horizontal => [l, t, r, b],
        // Lines start at the top and stack from the right.
        TextDirection::Down | TextDirection::EastAsian | TextDirection::StackedRtl => [t, r, b, l],
        // Lines start at the bottom and stack from the left.
        TextDirection::Up => [b, l, t, r],
        // Lines start at the top and stack from the left.
        TextDirection::Stacked | TextDirection::Mongolian => [t, l, b, r],
    }
}

/// How a character of the text must be turned about the middle of its box,
/// besides the turn of the line, to stand as it should on the page; `None`
/// when the turn of the line does it.
fn glyph_turn(direction: TextDirection, upright: bool) -> Option<Linear> {
    let map = linear(direction);
    let wanted = if upright {
        IDENTITY
    } else if direction == TextDirection::Up {
        COUNTER
    } else {
        CLOCKWISE
    };
    let fix = multiply(inverse(map), wanted);
    let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
    (!fix.iter().zip(IDENTITY).all(|(a, b)| near(*a, b))).then_some(fix)
}

/// Whether the characters of a direction need drawing one at a time: all
/// but the plain quarter turns, which turn every character with the line.
pub(super) fn needs_glyph_turns(direction: TextDirection) -> bool {
    !matches!(
        direction,
        TextDirection::Horizontal | TextDirection::Down | TextDirection::Up
    )
}

/// The runs of lines `lines` of a paragraph for a direction: all upright for
/// stacked text, the characters of East Asian text for the others that run
/// down, the plain runs otherwise.
pub(super) fn turned_runs(
    paragraph: &Paragraph,
    direction: TextDirection,
    lines: std::ops::Range<usize>,
) -> Vec<DrawRun<'_>> {
    if direction.is_stacked() {
        paragraph.draw_runs_stacked_in(lines)
    } else {
        paragraph.draw_runs_vertical_in(lines)
    }
}

/// Whether the glyphs of a run of [`turned_runs`] are turned one by one.
pub(super) fn run_is_turned(direction: TextDirection, run: &DrawRun<'_>) -> bool {
    glyph_turn(direction, run.upright).is_some()
}

/// Where one glyph of a turned run is moved and turned in text space, about
/// the middle of its box: back upright (or into its sideways stance) after
/// the turn of the line, and commas and full stops of East Asian text into
/// the top right of their box. `at` is the glyph's origin in the paragraph,
/// `advance` its advance. Only for runs where [`run_is_turned`].
pub(super) fn glyph_place(
    direction: TextDirection,
    run: &DrawRun<'_>,
    at: (f32, f32),
    advance: f32,
) -> Affine {
    let Some(fix) = glyph_turn(direction, run.upright) else {
        return Affine::IDENTITY;
    };
    let em = f64::from(run.face.size);
    let advance = f64::from(advance);
    // Stacked characters have their letter spacing after them: the
    // character is in the middle of what it and the spacing take.
    let spare = if direction.is_stacked() {
        (em - advance).max(0.0)
    } else {
        0.0
    };
    let centre = (f64::from(at.0) + advance / 2.0, f64::from(at.1 - run.mid));
    // The page's up and right, in text space: where commas and full stops
    // stand in a vertical line (the top right of their box).
    let (dx, dy) = if run.corner {
        apply(inverse(linear(direction)), (0.5 * em, -0.5 * em))
    } else {
        (0.0, 0.0)
    };
    Affine::translate((dx + spare / 2.0, dy)) * about(centre, fix)
}

/// Draw a paragraph whose characters may need turning one by one, at the
/// transform `base` (text space onto the page, the paragraph's top left at
/// its origin).
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_turned(
    ctx: &mut RenderContext,
    resources: &mut Resources,
    paragraph: &Paragraph,
    direction: TextDirection,
    scale: f32,
    base: Affine,
    buffer: &mut Vec<Glyph>,
    tint: Option<[u8; 3]>,
) {
    // A colour an animation effect gives the text: every glyph and line in it.
    let paint = |own| match tint {
        Some([r, g, b]) => color([r, g, b, 0xff]),
        None => color(own),
    };
    ctx.set_transform(base);
    for ([x0, y0, x1, y1], rgba) in paragraph.shades(f32::MIN, f32::MAX) {
        ctx.set_paint(color(rgba));
        ctx.fill_rect(&vello_cpu::kurbo::Rect::new(
            f64::from(x0),
            f64::from(y0),
            f64::from(x1),
            f64::from(y1),
        ));
    }
    for run in turned_runs(paragraph, direction, 0..paragraph.lines().len()) {
        let face = Face {
            font: &run.face.font,
            size: run.face.size,
            coords: &run.face.coords,
            embolden: run.face.embolden,
            skew: run.skew,
        };
        if glyph_turn(direction, run.upright).is_none() {
            buffer.clear();
            buffer.extend(run.glyphs.iter().map(|g| Glyph {
                id: g.id,
                x: g.x,
                y: g.y,
            }));
            ctx.set_transform(base);
            glyphs::draw_face_scaled(ctx, resources, &face, paint(run.color), buffer, run.x_scale);
            continue;
        }
        for (g, advance) in run.glyphs.iter().zip(&run.advances) {
            let place = glyph_place(direction, &run, (g.x, g.y), *advance);
            ctx.set_transform(base * place);
            buffer.clear();
            buffer.push(Glyph {
                id: g.id,
                x: g.x,
                y: g.y,
            });
            glyphs::draw_face_scaled(ctx, resources, &face, paint(run.color), buffer, run.x_scale);
        }
    }
    ctx.set_transform(base);
    for line in paragraph.decorations(f32::MIN, f32::MAX, scale) {
        match tint {
            Some(rgb) => {
                ctx.set_paint(color([rgb[0], rgb[1], rgb[2], 0xff]));
                let (x0, x1) = (f64::from(line.x0), f64::from(line.x1));
                let (y, t) = (f64::from(line.y), f64::from(line.thickness).max(0.5));
                ctx.fill_rect(&vello_cpu::kurbo::Rect::new(x0, y, x1, y + t));
            }
            None => crate::preview::draw_decoration(ctx, &line),
        }
    }
}

/// A point of the page's plane mapped back to text space.
pub(super) fn to_text_space(direction: TextDirection, from: (f64, f64)) -> (f64, f64) {
    apply(inverse(linear(direction)), from)
}

/// A key of the arrow keys as a move in text space. The arrow keys follow
/// the screen: in text that runs down the page, Down is the next character
/// and Left or Right is a line over, whichever way lines stack. `screen` is
/// the direction on the page (right, down), unit steps.
pub(super) fn arrow_in_text_space(direction: TextDirection, screen: (f64, f64)) -> (i32, i32) {
    let (x, y) = to_text_space(direction, screen);
    (x.round() as i32, y.round() as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lines_run_down_the_page_in_every_vertical_direction() {
        for direction in [
            TextDirection::Down,
            TextDirection::Up,
            TextDirection::EastAsian,
            TextDirection::Stacked,
            TextDirection::StackedRtl,
            TextDirection::Mongolian,
        ] {
            let along = apply(linear(direction), (1.0, 0.0));
            // Up runs up, everything else down.
            let want = if direction == TextDirection::Up {
                -1.0
            } else {
                1.0
            };
            assert_eq!(along, (0.0, want), "{direction:?}");
        }
    }

    #[test]
    fn lines_stack_to_the_side_the_standard_gives() {
        let across = |d| apply(linear(d), (0.0, 1.0)).0;
        // The first line is at the right in these: later lines go left.
        assert_eq!(across(TextDirection::Down), -1.0);
        assert_eq!(across(TextDirection::EastAsian), -1.0);
        assert_eq!(across(TextDirection::StackedRtl), -1.0);
        // And at the left in these.
        assert_eq!(across(TextDirection::Up), 1.0);
        assert_eq!(across(TextDirection::Stacked), 1.0);
        assert_eq!(across(TextDirection::Mongolian), 1.0);
    }

    #[test]
    fn the_start_of_the_lines_is_on_the_side_the_insets_say() {
        let page = [1, 2, 3, 4];
        assert_eq!(local_insets(TextDirection::Horizontal, page), [1, 2, 3, 4]);
        // `vert`: lines start at the top (page top is text left), the first
        // line is at the right (page right is text top).
        assert_eq!(local_insets(TextDirection::Down, page), [2, 3, 4, 1]);
        assert_eq!(local_insets(TextDirection::Up, page), [4, 1, 2, 3]);
        assert_eq!(local_insets(TextDirection::Stacked, page), [2, 1, 4, 3]);
    }

    #[test]
    fn characters_are_turned_back_only_where_the_line_does_not_do_it() {
        // `vert`: the line's turn is what everything gets.
        assert_eq!(glyph_turn(TextDirection::Down, false), None);
        assert_eq!(glyph_turn(TextDirection::Up, false), None);
        assert!(glyph_turn(TextDirection::Down, true).is_some());
        // `eaVert`: Latin lies on its side with the line, CJK stands.
        assert_eq!(glyph_turn(TextDirection::EastAsian, false), None);
        let back = glyph_turn(TextDirection::EastAsian, true).unwrap();
        assert_eq!(
            apply(multiply(linear(TextDirection::EastAsian), back), (3.0, 5.0)),
            (3.0, 5.0)
        );
        // Stacked: every character is upright on the page whatever the map.
        for direction in [TextDirection::Stacked, TextDirection::StackedRtl] {
            let fix = glyph_turn(direction, true).unwrap();
            let net = multiply(linear(direction), fix);
            assert_eq!(apply(net, (3.0, 5.0)), (3.0, 5.0), "{direction:?}");
        }
        // Mongolian: sideways letters keep the turn of `vert` although the
        // lines stack the other way.
        let fix = glyph_turn(TextDirection::Mongolian, false).unwrap();
        let net = multiply(linear(TextDirection::Mongolian), fix);
        assert_eq!(apply(net, (1.0, 0.0)), (0.0, 1.0));
        assert_eq!(apply(net, (0.0, 1.0)), (-1.0, 0.0));
    }

    #[test]
    fn arrow_keys_follow_the_screen() {
        let right = (1.0, 0.0);
        let down = (0.0, 1.0);
        // `eaVert`: Down is the next character, Left the next line.
        assert_eq!(arrow_in_text_space(TextDirection::EastAsian, down), (1, 0));
        assert_eq!(
            arrow_in_text_space(TextDirection::EastAsian, right),
            (0, -1)
        );
        // `vert270`: Up is the next character, Right the next line.
        assert_eq!(arrow_in_text_space(TextDirection::Up, (0.0, -1.0)), (1, 0));
        assert_eq!(arrow_in_text_space(TextDirection::Up, right), (0, 1));
        assert_eq!(
            arrow_in_text_space(TextDirection::Horizontal, right),
            (1, 0)
        );
    }
}
