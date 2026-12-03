//! Through wraps (`wp:wrapThrough`): text goes into the open places inside
//! the outline. A child of `tests`, for its helpers.

use super::*;
use aster_writer::{WrapPolygon, WrapText};

/// A "U": a block 21600 wide whose top has a notch from x 6000 to 15600,
/// 14000 deep.
const NOTCH: [(i64, i64); 8] = [
    (0, 0),
    (6000, 0),
    (6000, 14000),
    (15600, 14000),
    (15600, 0),
    (21600, 0),
    (21600, 21600),
    (0, 21600),
];

/// A picture 200 wide and 100 high 30 points into a column 260 wide (it
/// covers x 50 to 250 and y 20 to 120), wrapped around `NOTCH`.
fn notched(through: bool, side: WrapText) -> Document {
    let polygon = WrapPolygon::new(&NOTCH).map(|p| p.with_through(through));
    let float = Float {
        wrap_text: side,
        polygon,
        ..beside(FloatAt::Offset(30 * 12_700), 0, Wrap::Tight, 0)
    };
    floated_n(6, float, 200.0, 100.0, vec![])
}

/// The text of the first page: top, left and right of each stretch.
fn rows(layout: &Layout) -> Vec<(f32, f32, f32)> {
    let mut out = Vec::new();
    for frag in layout
        .frags
        .iter()
        .filter(|f| f.path == Path::body(0) && f.page == 0)
    {
        for r in frag
            .shaped
            .paragraph
            .rects_in(0..usize::MAX, frag.lines.clone())
        {
            out.push((frag.y + r[1], frag.x + r[0], frag.x + r[2]));
        }
    }
    out.sort_by(|a, b| a.partial_cmp(b).unwrap());
    out
}

/// The stretches of text inside the notch, which is x 105.6 to 194.4 and
/// y 20 to 85 on the page.
fn in_the_notch(rows: &[(f32, f32, f32)]) -> Vec<(f32, f32, f32)> {
    rows.iter()
        .copied()
        .filter(|(top, l, r)| *top >= 20.0 - 0.01 && *top < 75.0 && *l >= 105.0 && *r <= 195.0)
        .collect()
}

#[test]
fn a_through_wrap_lets_text_into_the_notch_of_its_outline() {
    let through = rows(&lay(&notched(true, WrapText::BothSides)));
    let inside = in_the_notch(&through);
    assert!(inside.len() >= 3, "{through:?}");
    // Nothing is in the solid part below the notch or in the arms beside it.
    for (top, l, r) in &through {
        if *top >= 85.0 && *top < 120.0 - 0.01 {
            assert!(*r <= 50.01 || *l >= 250.0 - 0.01, "{top} {l} {r}");
        }
        if *top < 75.0 && *top >= 20.0 - 0.01 {
            let on_arm = (*l < 105.0 && *r > 50.01) || (*r > 195.0 && *l < 250.0 - 0.01);
            assert!(!on_arm, "{top} {l} {r}");
        }
    }
}

#[test]
fn a_tight_wrap_with_the_same_outline_keeps_the_notch_clear() {
    let tight = rows(&lay(&notched(false, WrapText::BothSides)));
    assert!(in_the_notch(&tight).is_empty(), "{tight:?}");
    // Not a line crosses the picture.
    for (top, l, r) in &tight {
        if *top >= 20.0 - 0.01 && *top < 120.0 - 0.01 {
            assert!(*r <= 50.01 || *l >= 250.0 - 0.01, "{top} {l} {r}");
        }
    }
}

#[test]
fn a_notch_is_for_the_sides_the_text_may_go_on() {
    // Left only: text goes to the left of the picture, and a stretch inside
    // the outline is on its right.
    let left = rows(&lay(&notched(true, WrapText::Left)));
    assert!(in_the_notch(&left).is_empty(), "{left:?}");
    let right = rows(&lay(&notched(true, WrapText::Right)));
    assert!(in_the_notch(&right).is_empty(), "{right:?}");
    // The largest: the notch is the widest stretch on the lines it is on.
    let largest = rows(&lay(&notched(true, WrapText::Largest)));
    assert!(!in_the_notch(&largest).is_empty(), "{largest:?}");
}

#[test]
fn text_on_a_line_with_several_stretches_fills_each_that_is_wide_enough() {
    // A picture 200 wide with two notches: three solid arms, two stretches
    // of 72 points or more.
    let comb: [(i64, i64); 12] = [
        (0, 0),
        (3000, 0),
        (3000, 12000),
        (10500, 12000),
        (10500, 0),
        (12000, 0),
        (12000, 12000),
        (19000, 12000),
        (19000, 0),
        (21600, 0),
        (21600, 21600),
        (0, 21600),
    ];
    let polygon = WrapPolygon::new(&comb).map(|p| p.with_through(true));
    let float = Float {
        polygon,
        ..beside(FloatAt::Offset(30 * 12_700), 0, Wrap::Tight, 0)
    };
    let rows = rows(&lay(&floated_n(8, float, 200.0, 100.0, vec![])));
    // The first notch is x 50+27.8 to 50+97.2: 69 wide, too narrow; the
    // second is 50+111 to 50+175.9: 65 wide, too narrow. With nothing
    // usable the widest takes the text, and nothing crosses an arm.
    for (top, l, r) in &rows {
        if *top >= 20.0 - 0.01 && *top < 100.0 {
            let on_arm = |a: f32, b: f32| *l < b - 0.5 && *r > a + 0.5;
            assert!(
                !on_arm(50.0, 77.8) && !on_arm(147.2, 161.1) && !on_arm(225.9, 250.0),
                "{top} {l} {r}"
            );
        }
    }
}

/// The lines of the tight wrap around `NOTCH` as the code before the
/// through wrap laid them out (top, left, right of each stretch; numbers
/// taken from a build of that code): the notch stays clear, and text goes
/// to the sides the wrap allows.
const TIGHT_BOTH: [(f32, f32, f32); 13] = [
    (20.00, 20.00, 36.67),
    (31.78, 20.00, 43.27),
    (43.55, 20.00, 46.69),
    (55.33, 20.00, 32.55),
    (67.11, 20.00, 46.09),
    (78.89, 20.00, 38.42),
    (90.66, 20.00, 33.88),
    (102.44, 20.00, 37.03),
    (114.22, 20.00, 36.69),
    (126.00, 20.00, 272.14),
    (137.77, 20.00, 264.86),
    (149.55, 20.00, 276.38),
    (161.33, 20.00, 273.30),
];

const TIGHT_RIGHT: [(f32, f32, f32); 13] = [
    (20.00, 250.00, 266.67),
    (31.78, 250.00, 273.27),
    (43.55, 250.00, 276.69),
    (55.33, 250.00, 262.55),
    (67.11, 250.00, 276.09),
    (78.89, 250.00, 268.42),
    (90.66, 250.00, 263.88),
    (102.44, 250.00, 267.03),
    (114.22, 250.00, 266.69),
    (126.00, 20.00, 272.14),
    (137.77, 20.00, 264.86),
    (149.55, 20.00, 276.38),
    (161.33, 20.00, 273.30),
];

#[test]
fn a_tight_wrap_lays_out_the_same_lines_as_before_the_through_wrap() {
    let same = |got: Vec<(f32, f32, f32)>, want: &[(f32, f32, f32)], what: &str| {
        assert_eq!(got.len(), want.len(), "{what}: {got:?}");
        for (g, w) in got.iter().zip(want) {
            assert!(
                (g.0 - w.0).abs() < 0.02 && (g.1 - w.1).abs() < 0.02 && (g.2 - w.2).abs() < 0.02,
                "{what}: {g:?} against {w:?}"
            );
        }
    };
    same(
        rows(&lay(&notched(false, WrapText::BothSides))),
        &TIGHT_BOTH,
        "both",
    );
    same(
        rows(&lay(&notched(false, WrapText::Left))),
        &TIGHT_BOTH,
        "left",
    );
    same(
        rows(&lay(&notched(false, WrapText::Largest))),
        &TIGHT_BOTH,
        "largest",
    );
    same(
        rows(&lay(&notched(false, WrapText::Right))),
        &TIGHT_RIGHT,
        "right",
    );
}
