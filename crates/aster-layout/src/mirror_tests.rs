//! Mirror margins and the gutter at the top.

use std::sync::Arc;

use aster_writer::*;

use crate::{Item, Layout, Layouter, Page};

fn look() -> RunLook {
    RunLook {
        size: 10.0,
        ..RunLook::default()
    }
}

fn pb(text: &str) -> Block {
    Block::paragraph(Paragraph {
        runs: vec![Run::text(text, look())],
        base: look(),
        mark: look(),
        ..Paragraph::default()
    })
}

/// 300 by 200 points; left 20, right 50, top 20, bottom 20 points, a gutter
/// of 10.
fn section() -> Section {
    Section {
        page: (6_000, 4_000),
        margins: Margins {
            top: 400,
            right: 1_000,
            bottom: 400,
            left: 400,
            header: 200,
            footer: 200,
            gutter: 200,
        },
        ..Section::default()
    }
}

fn doc(section: Section, mirror: bool, top: bool) -> Document {
    Document {
        body: Story {
            blocks: (0..60).map(|i| pb(&format!("line {i}"))).collect(),
            part: None,
        },
        last_section: Arc::new(section),
        settings: Settings {
            mirror_margins: mirror,
            gutter_at_top: top,
            ..Settings::default()
        },
        ..Document::default()
    }
}

fn lay(document: &Document) -> Layout {
    Layouter::new().layout(document)
}

/// The left edge and the top of the first line of body text on the page.
fn first_line(page: &Page) -> (f32, f32) {
    page.items
        .iter()
        .find_map(|item| match item {
            Item::Text(t) if t.paragraph.text().starts_with("line") => Some((t.x, t.y)),
            _ => None,
        })
        .expect("body text")
}

#[test]
fn without_mirroring_every_page_has_the_gutter_on_the_left() {
    let layout = lay(&doc(section(), false, false));
    assert!(layout.pages.len() >= 3);
    for page in &layout.pages {
        let (x, _) = first_line(page);
        assert!((x - 30.0).abs() < 0.1, "x {x}");
    }
}

#[test]
fn mirrored_even_pages_swap_the_margins_and_keep_the_gutter_inside() {
    let layout = lay(&doc(section(), true, false));
    assert!(layout.pages.len() >= 3);
    for (i, page) in layout.pages.iter().enumerate() {
        let (x, _) = first_line(page);
        // Page 1 is odd: left margin and gutter. Page 2 is even: the right
        // margin (50) is on the left.
        let wanted = if i % 2 == 0 { 30.0 } else { 50.0 };
        assert!((x - wanted).abs() < 0.1, "page {} x {x}", i + 1);
        // The text area has the same width on both.
        let margin = layout.page_info(i).unwrap().margin;
        assert!((margin.width() - 220.0).abs() < 0.1);
        // The right edge: the right margin on the odd page, the left margin
        // and the gutter (20 + 10) on the even one.
        let right = if i % 2 == 0 {
            300.0 - 50.0
        } else {
            300.0 - 30.0
        };
        assert!((margin.x1 - right).abs() < 0.1, "page {}", i + 1);
    }
}

#[test]
fn the_parity_is_that_of_the_number_shown() {
    let mut s = section();
    s.page_number_start = Some(2);
    let layout = lay(&doc(s, true, false));
    // The first page is numbered 2: an even page.
    let (x0, _) = first_line(&layout.pages[0]);
    let (x1, _) = first_line(&layout.pages[1]);
    assert!((x0 - 50.0).abs() < 0.1, "{x0}");
    assert!((x1 - 30.0).abs() < 0.1, "{x1}");
}

#[test]
fn a_gutter_at_the_top_is_added_to_the_top_margin() {
    let plain = lay(&doc(section(), false, false));
    let top = lay(&doc(section(), false, true));
    let (px, py) = first_line(&plain.pages[0]);
    let (tx, ty) = first_line(&top.pages[0]);
    assert!((px - 30.0).abs() < 0.1);
    assert!((tx - 20.0).abs() < 0.1, "the left margin is alone: {tx}");
    assert!((ty - py - 10.0).abs() < 0.1, "{py} {ty}");
    // Fewer lines fit.
    assert!(top.pages.len() >= plain.pages.len());
}

#[test]
fn a_gutter_at_the_top_does_not_follow_the_mirroring_sideways() {
    let layout = lay(&doc(section(), true, true));
    let (x0, y0) = first_line(&layout.pages[0]);
    let (x1, y1) = first_line(&layout.pages[1]);
    assert!((x0 - 20.0).abs() < 0.1, "{x0}");
    assert!((x1 - 50.0).abs() < 0.1, "{x1}");
    assert!((y0 - y1).abs() < 0.1);
}

#[test]
fn headers_and_columns_follow_the_mirrored_page() {
    let mut s = section();
    s.columns = Columns {
        count: 2,
        space: 200,
        widths: Vec::new(),
        separator: false,
    };
    s.headers.default = Some(0);
    let mut document = doc(s, true, false);
    document.marginals = vec![Arc::new(Story {
        blocks: vec![pb("HEAD")],
        part: None,
    })];
    let layout = lay(&document);
    let head_x = |page: &Page| {
        page.items
            .iter()
            .find_map(|item| match item {
                Item::Text(t) if t.paragraph.text() == "HEAD" => Some(t.x),
                _ => None,
            })
            .expect("a header")
    };
    assert!((head_x(&layout.pages[0]) - 30.0).abs() < 0.1);
    assert!((head_x(&layout.pages[1]) - 50.0).abs() < 0.1);
    // The second column starts the same distance from the text area's left
    // edge on both pages.
    let columns = |page: &Page| -> Vec<f32> {
        let mut xs: Vec<f32> = page
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Text(t) if t.paragraph.text().starts_with("line") => Some(t.x),
                _ => None,
            })
            .collect();
        xs.sort_by(f32::total_cmp);
        xs.dedup_by(|a, b| (*a - *b).abs() < 0.1);
        xs
    };
    let (odd, even) = (columns(&layout.pages[0]), columns(&layout.pages[1]));
    assert_eq!(odd.len(), 2);
    assert_eq!(even.len(), 2);
    assert!(((odd[1] - odd[0]) - (even[1] - even[0])).abs() < 0.1);
    assert!((even[0] - odd[0] - 20.0).abs() < 0.1);
}

#[test]
fn odd_margins_with_mirroring_do_not_panic() {
    for (left, right, gutter) in [(0, 0, 0), (9_000, 100, 9_000), (-500, 7_000, 3_000)] {
        let mut s = section();
        s.margins.left = left;
        s.margins.right = right;
        s.margins.gutter = gutter;
        for top in [false, true] {
            let layout = lay(&doc(s.clone(), true, top));
            assert!(!layout.pages.is_empty());
        }
    }
}
