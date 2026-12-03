//! A list label stays with the first piece of its text beside a floating
//! object. A child of `tests`, for its helpers.

use super::*;
use aster_writer::WrapText;

/// A paragraph holding a floating picture `w` wide and 100 high, `x` points
/// from the left of the column (260 wide, from x = 20), then a list item with
/// a hanging indent whose first word is too long for a band of 35 points.
fn item_beside(float: Float, w: f64, numbered: bool, suffix: Suffix) -> Document {
    let mut anchor = paragraph("");
    anchor.runs = vec![picture(w, 100.0, Some(float)), Run::text("one", look())];
    let mut item = paragraph("Unbreakableword and then the rest of the point");
    item.props.indent_left = 720; // 36 pt
    item.props.first_line = -360; // label at 18 pt
    item.label = Some(Label {
        text: if numbered {
            "2.".into()
        } else {
            "\u{2022}".into()
        },
        look: look(),
        suffix,
        align: Align::Left,
    });
    doc(vec![Block::paragraph(anchor), Block::paragraph(item)])
}

fn square(side: WrapText, x: i64) -> Float {
    Float {
        wrap_text: side,
        ..beside(FloatAt::Offset(x * 12_700), 0, Wrap::Square, 0)
    }
}

fn tight_rectangle(side: WrapText, x: i64) -> Float {
    Float {
        wrap_text: side,
        polygon: aster_writer::WrapPolygon::new(&[(0, 0), (21600, 0), (21600, 21600), (0, 21600)]),
        ..beside(FloatAt::Offset(x * 12_700), 0, Wrap::Tight, 0)
    }
}

/// Left edge and top of the lines of block 1 (the item).
fn item_lines(layout: &Layout) -> Vec<(f32, f32)> {
    line_boxes(layout, 1)
        .into_iter()
        .map(|(x0, top, _)| (x0, top))
        .collect()
}

/// The item must start under the picture (its bottom is at y = 120), at the
/// place of the label, with the label and text on the same line.
fn assert_together(document: &Document, what: &str) {
    let layout = lay(document);
    let lines = item_lines(&layout);
    assert!(!lines.is_empty(), "{what}");
    for (x0, top) in &lines {
        assert!(
            *top >= 120.0 - 0.01,
            "{what}: line at {top} beside the picture"
        );
        let _ = x0;
    }
    // The label is on the first line, with the text after it.
    assert!((lines[0].0 - 38.0).abs() < 0.5, "{what}: {lines:?}");
    let texts = page_texts(&layout.pages[0]);
    assert!(
        texts.iter().any(|t| t.contains("Unbreakableword")),
        "{what}: {texts:?}"
    );
    let first = layout
        .frags
        .iter()
        .find(|f| f.path == Path::body(1))
        .unwrap();
    let line = &first.shaped.paragraph.lines()[0];
    assert!(
        line.clusters.end > 2,
        "{what}: the first line holds only the label"
    );
}

#[test]
fn a_bullet_is_not_left_alone_in_a_band_too_narrow_for_the_first_word() {
    // The picture covers x 20..245: 35 points are left on its right.
    for (side, name) in [
        (WrapText::Right, "right"),
        (WrapText::BothSides, "both"),
        (WrapText::Largest, "largest"),
    ] {
        for suffix in [Suffix::Tab, Suffix::Space] {
            assert_together(
                &item_beside(square(side, 0), 225.0, false, suffix),
                &format!("bullet {name} {suffix:?}"),
            );
            assert_together(
                &item_beside(square(side, 0), 225.0, true, suffix),
                &format!("number {name} {suffix:?}"),
            );
        }
    }
}

#[test]
fn the_same_on_the_left_and_with_a_tight_outline() {
    // The picture covers x 55..280: 35 points are left on its left.
    assert_together(
        &item_beside(square(WrapText::Left, 35), 225.0, false, Suffix::Tab),
        "left only",
    );
    assert_together(
        &item_beside(
            tight_rectangle(WrapText::Right, 0),
            225.0,
            false,
            Suffix::Tab,
        ),
        "tight right",
    );
    assert_together(
        &item_beside(
            tight_rectangle(WrapText::Largest, 0),
            225.0,
            true,
            Suffix::Tab,
        ),
        "tight largest",
    );
}

#[test]
fn a_band_that_holds_the_label_and_the_word_is_used_as_before() {
    // 100 points left on the right of the picture: label and word fit.
    let document = item_beside(square(WrapText::Right, 0), 160.0, false, Suffix::Tab);
    let layout = lay(&document);
    let first = layout
        .frags
        .iter()
        .find(|f| f.path == Path::body(1))
        .unwrap();
    let top = first.y + first.shaped.paragraph.lines()[0].top;
    assert!(
        top < 120.0 - 0.01,
        "the item should sit beside the picture: {top}"
    );
    let x0 = item_lines(&layout)[0].0;
    assert!(x0 >= 180.0 - 0.01, "{x0}");
}
