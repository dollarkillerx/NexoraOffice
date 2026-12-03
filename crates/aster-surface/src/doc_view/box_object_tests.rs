//! Text boxes as objects, new text boxes, wrap sides and crops in the view.

use std::sync::Arc;

use aster_writer::{
    Block, Document, Drawing, DrawingContent, Float, FloatAt, FloatAxis, FloatFrom, Inline,
    Margins, Paragraph, Path, Picture, Pos, Run, RunLook, Section, Story, StoryId, TextBox,
    TextBoxHost, TextBoxId, Wrap, WrapText,
};

use super::objects::ObjectKind;
use super::*;
use crate::text_surface::ImeEvent;

const PNG: [u8; 70] = [
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0x64, 0x60, 0xf8, 0x5f,
    0x0f, 0x00, 0x02, 0x87, 0x01, 0x80, 0xeb, 0x47, 0xba, 0x92, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

const PT: i64 = 12_700;

fn look() -> RunLook {
    RunLook {
        size: 10.0,
        ..RunLook::default()
    }
}

fn paragraph(text: &str) -> Paragraph {
    Paragraph {
        runs: vec![Run::text(text, look())],
        base: look(),
        mark: look(),
        ..Paragraph::default()
    }
}

fn pb(text: &str) -> Block {
    Block::paragraph(paragraph(text))
}

fn small() -> Section {
    Section {
        page: (6_000, 4_000),
        margins: Margins {
            top: 400,
            right: 400,
            bottom: 400,
            left: 400,
            header: 200,
            footer: 200,
            gutter: 0,
        },
        ..Section::default()
    }
}

fn float(wrap: Wrap) -> Float {
    Float {
        wrap_text: WrapText::BothSides,
        x: FloatAxis {
            from: FloatFrom::Margin,
            at: FloatAt::Offset(100 * PT),
        },
        y: FloatAxis {
            from: FloatFrom::Paragraph,
            at: FloatAt::Offset(5 * PT),
        },
        wrap,
        behind: false,
        distance: [0; 4],
        polygon: None,
    }
}

fn box_block(text: &str, blocks: Vec<Block>, float: Option<Float>) -> Block {
    let drawing = Drawing {
        size: (120 * PT, 60 * PT),
        content: DrawingContent::TextBox(TextBox {
            blocks,
            fill: None,
            line: None,
            insets: [0; 4],
            autofit: false,
            shape: None,
            direction: Default::default(),
        }),
        float,
        alt: None,
        vml: false,
    };
    let mut p = paragraph(text);
    p.runs
        .push(Run::object(Inline::Drawing(Arc::new(drawing)), look()));
    Block::paragraph(p)
}

fn picture_block(text: &str, vml: bool) -> Block {
    let drawing = Drawing {
        size: (60 * PT, 40 * PT),
        content: DrawingContent::Picture(Picture {
            image: Arc::from(PNG.to_vec()),
            crop: [0.0; 4],
        }),
        float: Some(float(Wrap::Square)),
        alt: None,
        vml,
    };
    let mut p = paragraph(text);
    p.runs
        .push(Run::object(Inline::Drawing(Arc::new(drawing)), look()));
    Block::paragraph(p)
}

fn doc_of(mut blocks: Vec<Block>) -> Document {
    blocks.extend((0..4).map(|i| pb(&format!("tail {i}"))));
    Document {
        body: Story { blocks, part: None },
        last_section: Arc::new(small()),
        ..Document::default()
    }
}

fn view_of(document: Document) -> DocView {
    let mut view = DocView::new(document);
    view.resize(600, 500, 1.0);
    view.set_zoom(Zoom::Percent(100.0));
    view
}

fn window_point(view: &DocView, page: usize, x: f32, y: f32) -> (f64, f64) {
    let rect = view.page_rect(page);
    let ppp = view.pixels_per_point();
    (rect.x0 + f64::from(x) * ppp, rect.y0 + f64::from(y) * ppp)
}

fn click_at(view: &mut DocView, (x, y): (f64, f64)) -> bool {
    let changed = view.press(x, y, 1, false);
    view.release();
    changed
}

fn id(nth: u32) -> StoryId {
    StoryId::TextBox(TextBoxId {
        host: TextBoxHost::Body,
        nth,
    })
}

fn box_texts(view: &DocView, story: StoryId) -> Vec<String> {
    view.document()
        .paragraphs_in(story)
        .iter()
        .map(|(_, p)| p.text())
        .collect()
}

fn frame(view: &DocView) -> aster_layout::Rect {
    view.layout().text_boxes(0)[0].1
}

fn boxed() -> DocView {
    view_of(doc_of(vec![
        pb("first line"),
        box_block(
            "anchor",
            vec![pb("alpha"), pb("beta")],
            Some(float(Wrap::Square)),
        ),
    ]))
}

fn drawing_size(view: &DocView, block: usize) -> (i64, i64) {
    let p = view.document().paragraph(&Path::body(block)).unwrap();
    p.runs
        .iter()
        .find_map(|r| match &r.kind {
            Inline::Drawing(d) => Some(d.size),
            _ => None,
        })
        .expect("a drawing")
}

/// Click on the left edge of the frame, half way down.
fn border_point(view: &DocView) -> (f64, f64) {
    let rect = frame(view);
    window_point(view, 0, rect.x0, (rect.y0 + rect.y1) / 2.0)
}

fn select_by_border(view: &mut DocView) {
    let point = border_point(view);
    click_at(view, point);
    assert_eq!(view.selected_text_box(), Some(id(0)));
}

#[test]
fn a_click_on_the_border_selects_the_box_and_esc_does_the_same_from_inside() {
    let mut view = boxed();
    assert_eq!(view.selected_text_box(), None);
    select_by_border(&mut view);
    let info = view.selected_object().expect("an object");
    assert_eq!(info.kind, ObjectKind::TextBox);
    assert!(!info.inline);
    // A click inside the box enters its text instead.
    let rect = frame(&view);
    let inside = window_point(&view, 0, rect.x0 + 12.0, rect.y0 + 6.0);
    click_at(&mut view, inside);
    assert_eq!(view.in_text_box(), Some(id(0)));
    assert_eq!(view.selected_text_box(), None);
    // Esc selects the box; the caret is not in it any more.
    assert!(view.select_text_box());
    assert_eq!(view.selected_text_box(), Some(id(0)));
    assert_eq!(view.in_text_box(), None);
    assert!(!view.select_text_box());
}

#[test]
fn enter_and_typing_go_into_a_selected_box_at_the_end() {
    let mut view = boxed();
    select_by_border(&mut view);
    assert!(view.enter());
    assert_eq!(view.in_text_box(), Some(id(0)));
    assert_eq!(box_texts(&view, id(0)), ["alpha", "beta"]);
    assert!(view.select_text_box());
    assert!(view.type_text("Z"));
    assert_eq!(box_texts(&view, id(0)), ["alpha", "betaZ"]);
}

#[test]
fn a_selected_box_is_dragged_nudged_and_resized_each_in_one_undo_step() {
    let mut view = boxed();
    let before = view.document().clone();
    select_by_border(&mut view);
    let first = view.selected_object().unwrap();
    // Move by the border.
    let from = border_point(&view);
    view.press(from.0, from.1, 1, false);
    view.drag(from.0 + 20.0, from.1 + 10.0);
    view.release();
    let moved = view.selected_object().unwrap();
    assert!(
        moved.rect.x0 > first.rect.x0,
        "{:?} {:?}",
        moved.rect,
        first.rect
    );
    assert!(view.undo());
    assert_eq!(view.selected_object().unwrap().rect, first.rect);
    assert!(!view.undo());
    // Nudge.
    assert!(view.nudge_object(1, 0));
    assert!(view.selected_object().unwrap().rect.x0 > first.rect.x0);
    assert!(view.undo());
    // Resize by the bottom right corner: free, then with Shift.
    let info = view.selected_object().unwrap();
    let corner = window_point(&view, 0, info.rect.x1, info.rect.y1);
    view.press(corner.0, corner.1, 1, false);
    assert!(view.is_resizing());
    view.drag_with_shift(corner.0 + 30.0, corner.1, false);
    assert!(view.release());
    let size = drawing_size(&view, 1);
    assert!(size.0 > 120 * PT);
    assert!((size.1 - 60 * PT).abs() < PT, "{size:?}");
    assert!(view.undo());
    let info = view.selected_object().unwrap();
    let corner = window_point(&view, 0, info.rect.x1, info.rect.y1);
    view.press(corner.0, corner.1, 1, false);
    view.drag_with_shift(corner.0 + 30.0, corner.1, true);
    view.release();
    let size = drawing_size(&view, 1);
    let ratio = size.0 as f64 / size.1 as f64;
    assert!((ratio - 2.0).abs() < 0.02, "{size:?}");
    assert!(view.undo());
    assert_eq!(view.document(), &before);
}

#[test]
fn delete_removes_the_box_and_undo_brings_it_back() {
    let mut view = boxed();
    select_by_border(&mut view);
    assert!(view.backspace(Unit::Cluster));
    assert!(view.document().text_box_sites().is_empty());
    assert!(view.undo());
    assert_eq!(view.document().text_box_sites().len(), 1);
    assert_eq!(box_texts(&view, id(0)), ["alpha", "beta"]);
}

#[test]
fn a_selected_box_takes_the_layouts_of_a_picture() {
    let mut view = boxed();
    select_by_border(&mut view);
    assert!(view.picture_layout().is_some());
    let before = view.document().clone();
    assert!(view.set_picture_layout(aster_writer::edit::PictureLayout::Inline));
    assert!(view.selected_object().unwrap().inline);
    assert_eq!(box_texts(&view, id(0)), ["alpha", "beta"]);
    assert!(view.undo());
    assert_eq!(view.document(), &before);
}

#[test]
fn nothing_happens_to_boxes_while_composing() {
    let mut view = boxed();
    select_by_border(&mut view);
    assert!(view.ime(ImeEvent::Preedit {
        text: "a".into(),
        cursor: Some((1, 1)),
    }));
    let before = view.document().clone();
    assert!(!view.can_insert_text_box());
    assert!(!view.insert_text_box());
    assert!(!view.set_wrap_side(WrapText::Left));
    assert!(!view.set_picture_crop([0.1; 4]));
    assert!(!view.select_text_box());
    assert_eq!(view.document(), &before);
}

#[test]
fn a_new_box_is_floating_with_the_caret_in_it_and_one_undo_step() {
    let mut view = view_of(doc_of(vec![pb("first line"), pb("second")]));
    let before = view.document().clone();
    assert!(!view.can_insert_text_box() || view.caret().is_some());
    view.set_selection(Pos::new(Path::body(0), 5), Pos::new(Path::body(0), 5));
    assert!(view.can_insert_text_box());
    assert!(view.insert_text_box());
    assert_eq!(view.in_text_box(), Some(id(0)));
    assert_eq!(box_texts(&view, id(0)), [""]);
    assert_eq!(
        view.document().paragraph(&Path::body(0)).unwrap().text(),
        "first\u{fffc} line"
    );
    // Typing lands in the box, and the box grows to fit its text.
    let height = drawing_size(&view, 0).1;
    assert!(view.type_text("one"));
    assert!(view.enter());
    assert!(view.type_text("two"));
    assert_eq!(box_texts(&view, id(0)), ["one", "two"]);
    assert!(drawing_size(&view, 0).1 > height);
    // No box inside a box.
    assert!(!view.can_insert_text_box());
    while view.undo() {}
    assert_eq!(view.document(), &before);
}

#[test]
fn opening_changes_no_extent_and_a_fitting_box_follows_its_text() {
    let mut view = view_of(doc_of(vec![pb("first"), pb("second")]));
    view.set_selection(Pos::new(Path::body(0), 0), Pos::new(Path::body(0), 0));
    assert!(view.insert_text_box());
    assert!(view.select_text_box());
    let layout_height = f64::from(frame(&view).height());
    let model = drawing_size(&view, 0).1 as f64 / PT as f64;
    assert!(
        (layout_height - model).abs() < 0.5,
        "{layout_height} {model}"
    );
}

#[test]
fn the_wrap_side_is_read_and_set_for_square_floats_only() {
    let mut view = boxed();
    select_by_border(&mut view);
    assert_eq!(view.wrap_side(), Some(WrapText::BothSides));
    let before = view.document().clone();
    assert!(view.set_wrap_side(WrapText::Left));
    assert_eq!(view.wrap_side(), Some(WrapText::Left));
    assert!(!view.set_wrap_side(WrapText::Left));
    assert!(view.undo());
    assert_eq!(view.document(), &before);
    // An inline box has none.
    assert!(view.set_picture_layout(aster_writer::edit::PictureLayout::Inline));
    assert_eq!(view.wrap_side(), None);
    assert!(!view.set_wrap_side(WrapText::Right));
}

fn select_picture(view: &mut DocView) {
    let rect = view.layout().pages[0]
        .items
        .iter()
        .find_map(|item| match item {
            aster_layout::Item::Picture(p) => Some(p.rect),
            _ => None,
        })
        .expect("a picture is drawn");
    let centre = window_point(
        view,
        0,
        (rect.x0 + rect.x1) / 2.0,
        (rect.y0 + rect.y1) / 2.0,
    );
    click_at(view, centre);
    assert!(view.selected_object().is_some());
}

#[test]
fn a_picture_is_cropped_and_the_size_follows() {
    let mut view = view_of(doc_of(vec![pb("first line"), picture_block("pic", false)]));
    select_picture(&mut view);
    assert_eq!(view.picture_crop(), Some([0.0; 4]));
    let before = view.document().clone();
    assert!(view.set_picture_crop([0.25, 0.0, 0.25, 0.5]));
    assert_eq!(view.picture_crop(), Some([0.25, 0.0, 0.25, 0.5]));
    let size = drawing_size(&view, 1);
    assert_eq!(size, (30 * PT, 20 * PT));
    assert!(!view.set_picture_crop([0.25, 0.0, 0.25, 0.5]));
    assert!(!view.set_picture_crop([0.6, 0.0, 0.4, 0.0]));
    assert!(!view.set_picture_crop([-0.1, 0.0, 0.0, 0.0]));
    assert!(view.undo());
    assert_eq!(view.document(), &before);
}

#[test]
fn a_picture_read_from_vml_cannot_be_cropped() {
    let mut view = view_of(doc_of(vec![pb("first line"), picture_block("pic", true)]));
    view.set_selection(Pos::new(Path::body(1), 3), Pos::new(Path::body(1), 4));
    assert_eq!(view.picture_crop(), None);
    assert!(!view.set_picture_crop([0.1; 4]));
    assert_eq!(view.wrap_side(), None);
}
