//! Tests of how shapes are drawn (presets, dashes, arrowheads, clipped
//! pictures), the fill, outline, arrowhead, rotate and flip commands, the
//! rotation handle and the new kinds of shape.

use std::sync::Arc;

use aster_slides::{
    Arrow, ArrowKind, ArrowSize, Dash, Fill, Frame, Geometry, Outline, Presentation, Role, Shape,
    Slide,
};

use super::editing::{Cursor, NewShape, Selection};
use super::{FillState, LineStyle, SlideView};

const RED: [u8; 4] = [0xFF, 0, 0, 0xFF];

fn view_with(shapes: Vec<Shape>) -> SlideView {
    let slide = Slide {
        shapes,
        ..Slide::default()
    };
    let mut view = SlideView::new(Arc::new(Presentation {
        slides: vec![slide],
        ..Presentation::default()
    }));
    view.resize(1600, 1000, 1.0);
    view.render();
    view
}

fn shape(geometry: Geometry) -> Shape {
    let mut shape = Shape::new(
        Frame::new(2_000_000, 2_000_000, 4_000_000, 2_000_000),
        geometry,
        Role::Shape,
    );
    shape.fill = Some(Fill::Solid(RED));
    shape
}

fn on_page(view: &SlideView, x: i64, y: i64) -> (f64, f64) {
    let page = view.page_rect();
    let per = page.width() / view.presentation.size.0 as f64;
    (page.x0 + x as f64 * per, page.y0 + y as f64 * per)
}

fn pixel(view: &mut SlideView, x: i64, y: i64) -> [u8; 4] {
    let (px, py) = on_page(view, x, y);
    let width = usize::from(view.size().0);
    let data = view.render().data_as_u8_slice();
    let at = (py as usize * width + px as usize) * 4;
    [data[at], data[at + 1], data[at + 2], data[at + 3]]
}

fn is_red(p: [u8; 4]) -> bool {
    p[0] > 200 && p[1] < 60 && p[2] < 60
}

#[test]
fn a_triangle_is_a_triangle_and_not_its_frame() {
    let mut view = view_with(vec![shape(Geometry::Other("triangle".to_owned()))]);
    // The middle of the frame is inside; the top-left corner is not.
    assert!(is_red(pixel(&mut view, 4_000_000, 3_200_000)));
    assert!(!is_red(pixel(&mut view, 2_100_000, 2_100_000)));
    // A shape that is not known is its frame.
    let mut view = view_with(vec![shape(Geometry::Other("noSuchShape".to_owned()))]);
    assert!(is_red(pixel(&mut view, 2_100_000, 2_100_000)));
}

#[test]
fn a_rounded_rectangle_honours_its_adjust_value() {
    let mut round = shape(Geometry::RoundRect);
    round.adjust = vec![("adj".to_owned(), 50_000.0)];
    let mut view = view_with(vec![round]);
    // With the largest radius the corner is far from filled.
    assert!(!is_red(pixel(&mut view, 2_060_000, 2_060_000)));
    let mut view = view_with(vec![shape(Geometry::RoundRect)]);
    assert!(is_red(pixel(&mut view, 2_200_000, 2_200_000)));
}

#[test]
fn a_dashed_outline_has_gaps_and_an_arrowhead_is_drawn() {
    let mut line = shape(Geometry::Rect);
    line.fill = None;
    let mut outline = Outline::new([0, 0, 0xFF, 0xFF], 76_200);
    let solid = {
        line.line = Some(outline);
        let mut view = view_with(vec![line.clone()]);
        count_blue(&mut view)
    };
    outline.dash = Dash::Dash;
    line.line = Some(outline);
    let mut view = view_with(vec![line]);
    assert!(count_blue(&mut view) < solid);

    let mut arrow = Shape::new(
        Frame::new(2_000_000, 3_000_000, 4_000_000, 0),
        Geometry::Line,
        Role::Shape,
    );
    let mut outline = Outline::new([0, 0, 0xFF, 0xFF], 12_700);
    arrow.line = Some(outline);
    let mut view = view_with(vec![arrow.clone()]);
    let plain = count_blue(&mut view);
    outline.tail = Some(Arrow {
        kind: ArrowKind::Triangle,
        width: ArrowSize::Large,
        length: ArrowSize::Large,
    });
    arrow.line = Some(outline);
    let mut view = view_with(vec![arrow]);
    assert!(count_blue(&mut view) > plain);
}

fn count_blue(view: &mut SlideView) -> usize {
    view.render()
        .data_as_u8_slice()
        .chunks(4)
        .filter(|p| p[2] > 200 && p[0] < 60 && p[1] < 60)
        .count()
}

#[test]
fn fill_and_outline_commands_act_on_what_takes_them() {
    let mut picture = Shape::new(Frame::new(0, 0, 100, 100), Geometry::Rect, Role::Picture);
    picture.picture = Some(aster_slides::Picture {
        image: Arc::from(&b"x"[..]),
        crop: [0.0; 4],
        ..Default::default()
    });
    let mut table = Shape::new(Frame::new(0, 0, 100, 100), Geometry::Rect, Role::Table);
    table.table = Some(aster_slides::Table::default());
    let mut view = view_with(vec![shape(Geometry::Rect), picture, table]);
    assert!(!view.can_set_fill());
    assert_eq!(view.shape_fill(), None);
    view.select_shape(0);
    assert_eq!(view.shape_fill(), Some(FillState::Solid(RED)));
    assert!(!view.set_shape_fill(Some(RED)), "nothing changes");
    assert!(view.set_shape_fill(Some([1, 2, 3, 255])));
    assert_eq!(view.shape_fill(), Some(FillState::Solid([1, 2, 3, 255])));
    assert!(view.set_shape_fill(None));
    assert_eq!(view.shape_fill(), Some(FillState::None));
    assert!(view.undo() && view.undo());
    assert_eq!(view.shape_fill(), Some(FillState::Solid(RED)));
    // The outline: none, then a dashed one; clamped width.
    assert_eq!(view.shape_line(), Some(None));
    let style = LineStyle {
        color: [0, 0, 0, 255],
        width: 500.0,
        dash: Dash::Dot,
    };
    assert!(view.set_shape_line(Some(style)));
    let now = view.shape_line().unwrap().unwrap();
    assert_eq!((now.width, now.dash), (100.0, Dash::Dot));
    assert!(view.set_shape_line(None));
    assert_eq!(view.shape_line(), Some(None));
    // A picture takes an outline, not a fill; a table neither.
    view.select_shape(1);
    assert!(!view.can_set_fill() && view.can_set_line());
    assert!(!view.set_shape_fill(Some(RED)));
    assert!(view.set_shape_line(Some(style)));
    view.select_shape(2);
    assert!(!view.can_set_line() && !view.can_rotate());
    assert!(!view.set_shape_line(Some(style)) && !view.rotate_by(90.0) && !view.flip(true));
}

#[test]
fn line_ends_need_a_line() {
    let mut line = Shape::new(
        Frame::new(1_000_000, 1_000_000, 3_000_000, 0),
        Geometry::Line,
        Role::Shape,
    );
    line.line = Some(Outline::new([0, 0, 0, 255], 12_700));
    let mut view = view_with(vec![line, shape(Geometry::Rect)]);
    view.select_shape(1);
    assert!(!view.can_set_line_ends() && view.line_ends().is_none());
    view.select_shape(0);
    let triangle = Arrow {
        kind: ArrowKind::Triangle,
        width: ArrowSize::Medium,
        length: ArrowSize::Medium,
    };
    assert!(view.set_line_ends(None, Some(triangle)));
    assert_eq!(view.line_ends(), Some((None, Some(triangle))));
    assert!(!view.set_line_ends(None, Some(triangle)));
    // Changing the colour keeps the ends.
    assert!(view.set_shape_line(Some(LineStyle {
        color: RED,
        width: 2.0,
        dash: Dash::Solid
    })));
    assert_eq!(view.line_ends(), Some((None, Some(triangle))));
    assert!(view.undo());
    assert!(view.undo());
    assert_eq!(view.line_ends(), Some((None, None)));
}

#[test]
fn rotate_and_flip_follow_the_screen() {
    let mut view = view_with(vec![shape(Geometry::Rect)]);
    view.select_shape(0);
    assert!(view.rotate_by(90.0));
    assert!(view.rotate_by(-180.0));
    assert_eq!(view.rotation(), Some(270.0));
    assert!(!view.rotate_by(360.0));
    assert!(view.flip(true));
    // A mirror of a turn of 270 is a turn of 90, with the flag set.
    assert_eq!(view.rotation(), Some(90.0));
    assert_eq!(view.flips(), Some((true, false)));
    assert!(view.flip(false));
    assert_eq!(view.flips(), Some((true, true)));
    assert!(view.undo() && view.undo() && view.undo() && view.undo());
    assert_eq!(view.rotation(), Some(0.0));
    assert_eq!(view.flips(), Some((false, false)));
}

#[test]
fn the_rotation_handle_turns_a_shape_with_snapping_and_one_step_of_undo() {
    let mut view = view_with(vec![shape(Geometry::Rect)]);
    view.select_shape(0);
    view.render();
    let frame = view.presentation().slides[0].shapes[0].frame;
    let (cx, top) = (frame.x + frame.width / 2, frame.y);
    let (hx, hy) = {
        let (x, y) = on_page(&view, cx, top);
        (x, y - 24.0)
    };
    assert_eq!(view.cursor_at(hx, hy), Cursor::Rotate);
    assert!(view.press(hx, hy, false, 1));
    // To the right of the centre, level with it: a quarter turn.
    let (mx, my) = on_page(&view, frame.x + frame.width / 2, frame.y + frame.height / 2);
    assert!(view.drag(mx + 200.0, my, false));
    assert!(view.drag(mx + 200.0, my - 70.0, true));
    assert!(view.release());
    let turned = view.presentation().slides[0].shapes[0].rotation;
    // 70 up in 200 across is 70.7 degrees: snapped to 75.
    assert_eq!(turned, 75.0);
    assert_eq!(view.depth(), 1);
    assert!(view.undo());
    assert_eq!(view.presentation().slides[0].shapes[0].rotation, 0.0);
    // The handle is gone while the shape is not selected.
    view.selection = Selection::None;
    assert_ne!(view.cursor_at(hx, hy), Cursor::Rotate);
}

#[test]
fn text_is_not_mirrored_by_a_flip_and_a_preset_has_its_text_rectangle() {
    let mut ellipse = shape(Geometry::Ellipse);
    let mut body = aster_slides::TextBody::default();
    body.ensure_paragraph();
    ellipse.text = Some(body);
    let (rect, _) = {
        let view = view_with(vec![ellipse.clone()]);
        view.placed(&ellipse)
    };
    let insets = super::shapes::text_insets(&ellipse);
    // An ellipse's text rectangle is smaller than its frame.
    assert!(insets[0] > 0.0 && insets[0] < ellipse.frame.width as f64 / 2.0);
    ellipse.flip_h = true;
    let turn = super::shapes::text_transform(&ellipse, rect);
    assert_eq!(turn.as_coeffs()[0], 1.0, "not mirrored");
    ellipse.flip_v = true;
    let turn = super::shapes::text_transform(&ellipse, rect);
    assert!((turn.as_coeffs()[0] + 1.0).abs() < 1e-9, "upside down");
}

#[test]
fn new_shapes_of_more_kinds() {
    let mut view = view_with(Vec::new());
    for (kind, name) in [
        (NewShape::Triangle, Some("triangle")),
        (NewShape::RightArrow, Some("rightArrow")),
    ] {
        assert!(view.insert_shape(kind));
        let shape = view.presentation().slides[0].shapes.last().unwrap().clone();
        assert_eq!(shape.geometry.preset_name(), name);
        assert!(shape.fill.is_some() && shape.line.is_some() && shape.text.is_some());
    }
    assert!(view.insert_shape(NewShape::Arrow));
    let arrow = view.presentation().slides[0].shapes.last().unwrap().clone();
    assert_eq!(arrow.geometry, Geometry::Line);
    assert_eq!(arrow.line.unwrap().tail.unwrap().kind, ArrowKind::Triangle);
    assert!(view.insert_shape(NewShape::Line));
    let line = view.presentation().slides[0].shapes.last().unwrap().clone();
    assert!(line.line.unwrap().tail.is_none());
}

#[test]
fn dashed_cell_borders_draw() {
    use aster_slides::{Table, TableCell, TableRow};
    let mut outline = Outline::new([0, 0, 0xFF, 0xFF], 25_400);
    outline.dash = Dash::Dash;
    let cell = TableCell {
        borders: [Some(outline); 4],
        ..TableCell::default()
    };
    let mut table = Shape::new(
        Frame::new(1_000_000, 1_000_000, 4_000_000, 2_000_000),
        Geometry::Rect,
        Role::Table,
    );
    table.table = Some(Table {
        columns: vec![4_000_000],
        rows: vec![TableRow {
            height: 2_000_000,
            cells: vec![cell],
            ..Default::default()
        }],
        ..Default::default()
    });
    let mut view = view_with(vec![table]);
    assert!(count_blue(&mut view) > 0);
}

#[test]
fn commands_commit_a_composition_first() {
    let mut view = view_with(vec![shape(Geometry::Rect)]);
    view.select_shape(0);
    assert!(!view.is_composing());
    assert!(view.set_shape_fill(None));
    assert!(!view.is_composing());
}

/// An empty title placeholder, the frame given.
fn empty_title(frame: Frame) -> Shape {
    let mut title = Shape::new(frame, Geometry::Rect, Role::Title);
    title.placeholder = Some(aster_slides::Placeholder {
        kind: "title".to_owned(),
        idx: None,
    });
    let mut body = aster_slides::TextBody::default();
    body.ensure_paragraph();
    title.text = Some(body);
    title
}

/// Pixels of the page region `[x, x + w) x [y, y + h)` (EMU) that are not
/// the colour `of`.
fn pixels_not(view: &mut SlideView, x: i64, y: i64, w: i64, h: i64, of: [u8; 4]) -> usize {
    let (x0, y0) = on_page(view, x, y);
    let (x1, y1) = on_page(view, x + w, y + h);
    let width = usize::from(view.size().0);
    let data = view.render().data_as_u8_slice();
    let mut count = 0;
    for py in (y0.ceil() as usize)..(y1.floor() as usize) {
        for px in (x0.ceil() as usize)..(x1.floor() as usize) {
            let at = (py * width + px) * 4;
            if data[at..at + 4] != of {
                count += 1;
            }
        }
    }
    count
}

#[test]
fn the_prompt_of_an_empty_placeholder_is_covered_by_shapes_above_it() {
    let title = Frame::new(1_000_000, 1_000_000, 6_000_000, 1_500_000);
    // The prompt and the dotted frame show on their own.
    let mut view = view_with(vec![empty_title(title)]);
    let page = [0xFF, 0xFF, 0xFF, 0xFF];
    assert!(pixels_not(&mut view, 1_000_000, 1_000_000, 6_000_000, 1_500_000, page) > 20);
    // A filled rectangle above it (later in the list) covers all of it.
    let mut cover = shape(Geometry::Rect);
    cover.frame = Frame::new(800_000, 800_000, 6_400_000, 1_900_000);
    let mut view = view_with(vec![empty_title(title), cover.clone()]);
    assert_eq!(
        pixels_not(&mut view, 1_000_000, 1_000_000, 6_000_000, 1_500_000, RED),
        0
    );
    // A rectangle below it does not: the prompt is on top.
    let mut view = view_with(vec![cover, empty_title(title)]);
    assert!(pixels_not(&mut view, 1_000_000, 1_000_000, 6_000_000, 1_500_000, RED) > 20);
}
