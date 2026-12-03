//! Text along the outline of a picture (tight wrap with a polygon). A
//! child of `tests`, for its helpers.

use super::*;

/// A picture 80 wide and 100 high, 100 points from the left of a column 260
/// wide (so it covers x 120 to 200 and y 20 to 120), tightly wrapped.
fn tight(polygon: Option<&[(i64, i64)]>, side: aster_writer::WrapText) -> Document {
    let float = Float {
        wrap_text: side,
        polygon: polygon.and_then(aster_writer::WrapPolygon::new),
        ..beside(FloatAt::Offset(100 * 12_700), 0, Wrap::Tight, 0)
    };
    floated_n(4, float, 80.0, 100.0, vec![])
}

/// `stretches` of the first page only.
fn first_page(layout: &Layout) -> Vec<(f32, f32, f32)> {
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

const TRIANGLE: [(i64, i64); 3] = [(10800, 0), (21600, 21600), (0, 21600)];

#[test]
fn text_follows_the_outline_of_a_triangle() {
    use aster_writer::WrapText;
    let rows = first_page(&lay(&tight(Some(&TRIANGLE), WrapText::BothSides)));
    let beside: Vec<_> = rows.iter().filter(|r| r.0 < 120.0 - 0.01).collect();
    assert!(beside.len() >= 8, "{rows:?}");
    // The stretch on the left of the picture gets shorter going down: the
    // longest line is at the top, where the triangle is a point.
    let lefts: Vec<f32> = beside.iter().filter(|r| r.1 < 120.0).map(|r| r.2).collect();
    assert!(lefts.len() >= 4, "{beside:?}");
    let near_top = lefts[0].max(lefts[1]);
    let near_bottom = lefts[lefts.len() - 2].max(lefts[lefts.len() - 1]);
    assert!(
        near_top > 130.0,
        "top lines end at {near_top} (the rectangle would end at 120): {lefts:?}"
    );
    assert!(near_bottom < 125.0, "{lefts:?}");
    // On the right the text starts further left going down.
    let rights: Vec<f32> = beside
        .iter()
        .filter(|r| r.1 >= 120.0)
        .map(|r| r.1)
        .collect();
    assert!(rights.len() >= 4, "{beside:?}");
    let (first, last) = (rights[0].min(rights[1]), rights[rights.len() - 1]);
    assert!(first < 185.0 && last > 195.0, "{rights:?}");
    // Below the picture the text takes the whole column.
    for r in rows.iter().filter(|r| r.0 >= 120.0 - 0.01) {
        assert!((r.1 - 20.0).abs() < 0.01, "{r:?}");
    }
}

#[test]
fn without_a_polygon_or_with_a_damaged_one_the_rectangle_is_kept_clear() {
    use aster_writer::WrapText;
    for polygon in [
        None,
        Some(&TRIANGLE[..2]),
        Some(&[(5, 5), (5, 5), (5, 5)][..]),
    ] {
        let rows = first_page(&lay(&tight(polygon, WrapText::BothSides)));
        let beside: Vec<_> = rows.iter().filter(|r| r.0 < 120.0 - 0.01).collect();
        assert!(!beside.is_empty());
        for r in beside {
            assert!(r.2 <= 120.01 || r.1 >= 200.0 - 0.01, "{r:?}");
        }
    }
}

#[test]
fn the_outline_honours_the_side_text_goes_on() {
    use aster_writer::WrapText;
    let rows = first_page(&lay(&tight(Some(&TRIANGLE), WrapText::Right)));
    for r in rows.iter().filter(|r| r.0 < 120.0 - 0.01) {
        // Everything is on the right: the left is kept clear to the edge.
        assert!(r.1 >= 120.0 - 0.01, "{r:?}");
    }
    let rows = first_page(&lay(&tight(Some(&TRIANGLE), WrapText::Left)));
    for r in rows.iter().filter(|r| r.0 < 120.0 - 0.01) {
        assert!(r.2 <= 200.01, "{r:?}");
    }
}
