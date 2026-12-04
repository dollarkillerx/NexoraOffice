//! Tests of gradient and picture fills, shadows, arrowheads that take the
//! line back, caps, flipped and turned text, and the commands for gradients,
//! transparency and arrowhead sizes.

use std::sync::Arc;

use aster_slides::{
    Arrow, ArrowKind, ArrowSize, Fill, Frame, Geometry, Gradient, GradientPath, LineCap, Outline,
    PictureFill, PictureMode, Presentation, Role, Run, Shadow, Shape, Slide, TextBody,
    TextDirection, Tile,
};
use vello_cpu::Pixmap;
use vello_cpu::peniko::color::PremulRgba8;

use super::SlideView;
use super::fill_commands::ArrowEnd;

const WHITE: [u8; 4] = [0xFF; 4];
const BLACK: [u8; 4] = [0, 0, 0, 0xFF];
const RED: [u8; 4] = [0xFF, 0, 0, 0xFF];
const BLUE: [u8; 4] = [0, 0, 0xFF, 0xFF];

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

/// A wide rectangle, 4 by 2 million EMU, with this fill.
fn filled(fill: Fill) -> Shape {
    let mut shape = Shape::new(
        Frame::new(2_000_000, 2_000_000, 4_000_000, 2_000_000),
        Geometry::Rect,
        Role::Shape,
    );
    shape.fill = Some(fill);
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

fn near(p: [u8; 4], want: [u8; 4], by: i32) -> bool {
    (0..3).all(|i| (i32::from(p[i]) - i32::from(want[i])).abs() <= by)
}

/// A PNG of two columns: the left red, the right blue.
fn two_columns() -> Arc<[u8]> {
    let mut pixmap = Pixmap::new(2, 1);
    let data = pixmap.data_mut();
    for (pixel, rgba) in data.iter_mut().zip([RED, BLUE]) {
        *pixel = PremulRgba8 {
            r: rgba[0],
            g: rgba[1],
            b: rgba[2],
            a: 255,
        };
    }
    Arc::from(pixmap.into_png().unwrap())
}

fn gradient(stops: Vec<(f32, [u8; 4])>) -> Gradient {
    Gradient {
        stops,
        ..Gradient::default()
    }
}

#[test]
fn a_linear_gradient_runs_across_the_shape_at_its_angle() {
    let across = Fill::Gradient(gradient(vec![(0.0, RED), (1.0, BLUE)]));
    let mut view = view_with(vec![filled(across)]);
    let (left, middle, right) = (
        pixel(&mut view, 2_050_000, 3_000_000),
        pixel(&mut view, 4_000_000, 3_000_000),
        pixel(&mut view, 5_950_000, 3_000_000),
    );
    assert!(left[0] > 230 && left[2] < 30, "{left:?}");
    assert!(right[2] > 230 && right[0] < 30, "{right:?}");
    assert!(near(middle, [128, 0, 128, 255], 20), "{middle:?}");
    // Down: top and bottom.
    let down = Fill::Gradient(Gradient {
        angle: 90.0,
        ..gradient(vec![(0.0, RED), (1.0, BLUE)])
    });
    let mut view = view_with(vec![filled(down)]);
    assert!(pixel(&mut view, 4_000_000, 2_050_000)[0] > 230);
    assert!(pixel(&mut view, 4_000_000, 3_950_000)[2] > 230);
}

#[test]
fn a_scaled_angle_follows_the_proportions_of_the_shape() {
    let at_45 = |scaled: bool| {
        let fill = Fill::Gradient(Gradient {
            angle: 45.0,
            scaled,
            ..gradient(vec![(0.0, BLACK), (1.0, WHITE)])
        });
        let mut view = view_with(vec![filled(fill)]);
        // The top-right and the bottom-left corners.
        let top_right = pixel(&mut view, 5_900_000, 2_100_000)[0];
        let bottom_left = pixel(&mut view, 2_100_000, 3_900_000)[0];
        i32::from(top_right) - i32::from(bottom_left)
    };
    // Scaled, the lines of equal colour run along the diagonal: the corners
    // on it have the same colour. Not scaled, they do not.
    assert!(at_45(true).abs() < 20, "{}", at_45(true));
    assert!(at_45(false) > 60, "{}", at_45(false));
}

#[test]
fn path_gradients_start_at_their_focus() {
    for path in [
        GradientPath::Circle,
        GradientPath::Rect,
        GradientPath::Shape,
    ] {
        let fill = Fill::Gradient(Gradient {
            path: Some(path),
            ..gradient(vec![(0.0, WHITE), (1.0, BLACK)])
        });
        let mut view = view_with(vec![filled(fill)]);
        let centre = pixel(&mut view, 4_000_000, 3_000_000);
        let corner = pixel(&mut view, 2_030_000, 2_030_000);
        assert!(centre[0] > 225, "{path:?} {centre:?}");
        assert!(corner[0] < 40, "{path:?} {corner:?}");
        let between = pixel(&mut view, 3_000_000, 3_000_000);
        assert!(between[0] > corner[0] && between[0] < centre[0], "{path:?}");
    }
    // The focus in the top-left corner.
    let fill = Fill::Gradient(Gradient {
        path: Some(GradientPath::Circle),
        focus: [0.0, 0.0, 1.0, 1.0],
        ..gradient(vec![(0.0, WHITE), (1.0, BLACK)])
    });
    let mut view = view_with(vec![filled(fill)]);
    assert!(pixel(&mut view, 2_030_000, 2_030_000)[0] > 225);
    assert!(pixel(&mut view, 5_970_000, 3_970_000)[0] < 40);
}

#[test]
fn a_gradient_that_does_not_turn_with_its_shape_keeps_its_page_direction() {
    let turned = |rotate_with_shape: bool| {
        let fill = Fill::Gradient(Gradient {
            rotate_with_shape,
            ..gradient(vec![(0.0, BLACK), (1.0, WHITE)])
        });
        let mut shape = filled(fill);
        shape.rotation = 90.0;
        let mut view = view_with(vec![shape]);
        // The shape now stands up: 2 wide, 4 tall around (4 000 000, 3 000 000).
        let left = pixel(&mut view, 3_100_000, 3_000_000)[0];
        let right = pixel(&mut view, 4_900_000, 3_000_000)[0];
        let top = pixel(&mut view, 4_000_000, 1_100_000)[0];
        let bottom = pixel(&mut view, 4_000_000, 4_900_000)[0];
        (
            i32::from(right) - i32::from(left),
            i32::from(bottom) - i32::from(top),
        )
    };
    let (across, down) = turned(true);
    assert!(across.abs() < 40 && down > 100, "{across} {down}");
    let (across, down) = turned(false);
    assert!(across > 100 && down.abs() < 40, "{across} {down}");
}

#[test]
fn a_gradient_with_clear_stops_shows_the_page() {
    let fill = Fill::Gradient(gradient(vec![(0.0, [0, 0, 0, 0]), (1.0, [0, 0, 0, 0])]));
    let mut view = view_with(vec![filled(fill)]);
    assert!(near(pixel(&mut view, 4_000_000, 3_000_000), WHITE, 3));
    // Rectangular rings with a clear colour too.
    let fill = Fill::Gradient(Gradient {
        path: Some(GradientPath::Rect),
        ..gradient(vec![(0.0, [0, 0, 0, 0]), (1.0, [0, 0, 0, 0])])
    });
    let mut view = view_with(vec![filled(fill)]);
    assert!(near(pixel(&mut view, 4_000_000, 3_000_000), WHITE, 3));
    // Half clear black over white is grey, also in rings.
    let fill = Fill::Gradient(Gradient {
        path: Some(GradientPath::Rect),
        ..gradient(vec![(0.0, [0, 0, 0, 128]), (1.0, [0, 0, 0, 128])])
    });
    let mut view = view_with(vec![filled(fill)]);
    // Off the seams between the rings.
    let grey = pixel(&mut view, 3_030_000, 2_520_000);
    assert!(near(grey, [127, 127, 127, 255], 6), "{grey:?}");
}

#[test]
fn a_picture_is_stretched_over_the_area_inset_by_its_offsets() {
    let mut picture = PictureFill::new(two_columns());
    let mut view = view_with(vec![filled(Fill::Picture(picture.clone()))]);
    assert!(near(pixel(&mut view, 2_500_000, 3_000_000), RED, 20));
    assert!(near(pixel(&mut view, 5_500_000, 3_000_000), BLUE, 20));
    // Inset by half from the left: the left half is bare.
    picture.mode = PictureMode::Stretch {
        insets: [0.5, 0.0, 0.0, 0.0],
    };
    let mut view = view_with(vec![filled(Fill::Picture(picture.clone()))]);
    assert!(near(pixel(&mut view, 2_500_000, 3_000_000), WHITE, 3));
    assert!(near(pixel(&mut view, 3_900_000, 3_000_000), WHITE, 3));
    assert!(pixel(&mut view, 4_300_000, 3_000_000)[0] > 200);
    assert!(near(pixel(&mut view, 5_500_000, 3_000_000), BLUE, 20));
    // Cropped: only the blue column is left, over the whole frame.
    picture.mode = PictureMode::default();
    picture.crop = [0.5, 0.0, 0.0, 0.0];
    let mut view = view_with(vec![filled(Fill::Picture(picture.clone()))]);
    // (Bilinear sampling blends the left edge with the red column cut away.)
    assert!(near(pixel(&mut view, 5_500_000, 3_000_000), BLUE, 20));
    assert!(pixel(&mut view, 2_500_000, 3_000_000)[0] < 128);
    // Half opaque over the white page.
    picture.crop = [0.0; 4];
    picture.alpha = 0.5;
    let mut view = view_with(vec![filled(Fill::Picture(picture))]);
    let faint = pixel(&mut view, 2_500_000, 3_000_000);
    assert!(near(faint, [255, 128, 128, 255], 10), "{faint:?}");
}

#[test]
fn a_picture_fill_is_cut_to_the_outline_and_a_damaged_one_draws_nothing() {
    let mut ellipse = filled(Fill::Picture(PictureFill::new(two_columns())));
    ellipse.geometry = Geometry::Ellipse;
    let mut view = view_with(vec![ellipse]);
    assert!(near(pixel(&mut view, 2_500_000, 3_000_000), RED, 20));
    // The frame's corner is outside the ellipse.
    assert!(near(pixel(&mut view, 2_050_000, 2_050_000), WHITE, 3));
    let damaged = Fill::Picture(PictureFill::new(Arc::from(&b"not a picture"[..])));
    let mut view = view_with(vec![filled(damaged)]);
    assert!(near(pixel(&mut view, 4_000_000, 3_000_000), WHITE, 3));
}

#[test]
fn a_tiled_picture_repeats_and_mirrors() {
    // Two pixels at 96 dpi scaled 100 times: 1 905 000 EMU wide.
    let tile_width = 1_905_000;
    let tiled = |flip: (bool, bool), align: (f32, f32)| {
        let picture = PictureFill {
            mode: PictureMode::Tile(Tile {
                scale: (100.0, 100.0),
                flip,
                align,
                ..Tile::default()
            }),
            ..PictureFill::new(two_columns())
        };
        view_with(vec![filled(Fill::Picture(picture))])
    };
    let left = 2_000_000;
    let mut view = tiled((false, false), (0.0, 0.0));
    // Red then blue in each copy.
    assert!(near(
        pixel(&mut view, left + tile_width / 4, 3_000_000),
        RED,
        20
    ));
    assert!(near(
        pixel(&mut view, left + tile_width * 3 / 4, 3_000_000),
        BLUE,
        20
    ));
    assert!(near(
        pixel(&mut view, left + tile_width + tile_width / 4, 3_000_000),
        RED,
        20
    ));
    // Mirrored across: the second copy is blue then red.
    let mut view = tiled((true, false), (0.0, 0.0));
    assert!(near(
        pixel(&mut view, left + tile_width + tile_width / 4, 3_000_000),
        BLUE,
        20
    ));
    // Aligned to the right: the last copy ends at the frame's edge.
    let mut view = tiled((false, false), (1.0, 0.0));
    assert!(near(
        pixel(&mut view, 6_000_000 - tile_width / 4, 3_000_000),
        BLUE,
        20
    ));
    assert!(near(
        pixel(&mut view, 6_000_000 - tile_width * 3 / 4, 3_000_000),
        RED,
        20
    ));
}

#[test]
fn a_shadow_falls_to_the_side_of_the_shape_it_belongs_to() {
    let shadow = |blur: i64, rotate: bool| Shadow {
        color: BLACK,
        blur,
        distance: 400_000,
        direction: 0.0,
        rotate_with_shape: rotate,
    };
    // To the right: the strip right of the frame is dark, left of it is not.
    let mut shape = filled(Fill::Solid(RED));
    shape.shadow = Some(shadow(0, true));
    let mut view = view_with(vec![shape.clone()]);
    assert!(pixel(&mut view, 6_200_000, 3_000_000)[0] < 30);
    assert!(near(pixel(&mut view, 1_800_000, 3_000_000), WHITE, 3));
    assert!(near(pixel(&mut view, 6_600_000, 3_000_000), WHITE, 3));
    // The shape is in front of it.
    assert!(near(pixel(&mut view, 3_000_000, 3_000_000), RED, 3));
    // Blurred, a box: the dark fades out over the blur radius.
    shape.shadow = Some(shadow(300_000, true));
    let mut view = view_with(vec![shape.clone()]);
    let near_edge = pixel(&mut view, 6_100_000, 3_000_000)[0];
    let far = pixel(&mut view, 6_700_000, 3_000_000)[0];
    assert!(near_edge < far && far > 200, "{near_edge} {far}");
    // Blurred, not a box: copies, still faint further out.
    let mut round = shape.clone();
    round.geometry = Geometry::Ellipse;
    let mut view = view_with(vec![round]);
    let inside = pixel(&mut view, 6_000_000, 3_000_000)[0];
    let outside = pixel(&mut view, 6_500_000, 3_000_000)[0];
    assert!(inside < outside, "{inside} {outside}");
    // Half transparent: grey.
    shape.shadow = Some(Shadow {
        color: [0, 0, 0, 128],
        ..shadow(0, true)
    });
    let mut view = view_with(vec![shape.clone()]);
    assert!(near(
        pixel(&mut view, 6_200_000, 3_000_000),
        [127, 127, 127, 255],
        6
    ));
    // A direction that turns with the shape: turned by a quarter, "right"
    // is down on the page.
    shape.shadow = Some(shadow(0, true));
    shape.rotation = 90.0;
    let mut view = view_with(vec![shape.clone()]);
    // The shape stands 2 wide and 4 tall; its shadow is 0.4 below it.
    assert!(pixel(&mut view, 4_000_000, 5_200_000)[0] < 30);
    shape.shadow = Some(shadow(0, false));
    let mut view = view_with(vec![shape]);
    assert!(pixel(&mut view, 5_200_000, 3_000_000)[0] < 30);
    // Nothing to cast it from: no fill, no outline.
    let mut empty = filled(Fill::Solid(RED));
    empty.fill = None;
    empty.shadow = Some(shadow(0, true));
    let mut view = view_with(vec![empty]);
    assert!(near(pixel(&mut view, 6_200_000, 3_000_000), WHITE, 3));
}

fn arrow_line(alpha: u8, cap: LineCap) -> Shape {
    let mut line = Shape::new(
        Frame::new(2_000_000, 3_000_000, 4_000_000, 0),
        Geometry::Line,
        Role::Shape,
    );
    let mut outline = Outline::new([0, 0, 0xFF, alpha], 76_200);
    outline.cap = cap;
    outline.tail = Some(Arrow {
        kind: ArrowKind::Triangle,
        width: ArrowSize::Large,
        length: ArrowSize::Large,
    });
    line.line = Some(outline);
    line
}

#[test]
fn a_line_stops_where_its_arrowhead_begins() {
    // Half clear: anything drawn twice would be darker. The head is about
    // 5 line widths long (381 000 EMU) and 5 wide.
    let mut view = view_with(vec![arrow_line(128, LineCap::Flat)]);
    let on_axis = pixel(&mut view, 5_850_000, 3_000_000);
    let off_axis = pixel(&mut view, 5_850_000, 3_000_000 - 50_000);
    // Inside the head and under where the line would be.
    assert!(near(on_axis, off_axis, 4), "{on_axis:?} {off_axis:?}");
    assert!(on_axis[0] < 200, "{on_axis:?}");
    // The line itself, before the head, is there.
    assert!(pixel(&mut view, 4_000_000, 3_000_000)[0] < 200);
}

#[test]
fn caps_decide_whether_a_line_reaches_past_its_end() {
    let mut line = arrow_line(255, LineCap::Flat);
    line.line.as_mut().unwrap().tail = None;
    let past = |cap: LineCap| {
        let mut line = line.clone();
        line.line.as_mut().unwrap().cap = cap;
        let mut view = view_with(vec![line]);
        // Just beyond the end, on the axis.
        pixel(&mut view, 6_000_000 + 30_000, 3_000_000)
    };
    assert!(near(past(LineCap::Flat), WHITE, 3));
    assert!(past(LineCap::Round)[0] < 100);
    assert!(past(LineCap::Square)[0] < 100);
}

fn text_shape(direction: TextDirection) -> Shape {
    let mut shape = Shape::new(
        Frame::new(2_000_000, 2_000_000, 6_000_000, 1_000_000),
        Geometry::Rect,
        Role::Shape,
    );
    shape.text = Some(TextBody {
        paragraphs: vec![aster_slides::Paragraph {
            runs: vec![Run::new("長い文字列のテキスト ".repeat(8), 18.0)],
            ..aster_slides::Paragraph::default()
        }],
        direction,
        ..TextBody::default()
    });
    shape
}

#[test]
fn a_vertical_text_body_is_laid_out_in_a_turned_rectangle() {
    let view = view_with(vec![]);
    let _ = view;
    let mut shaper = aster_text::Shaper::new();
    let per = 1600.0 / 12_192_000.0;
    let mut widest = |direction: TextDirection| {
        let shape = text_shape(direction);
        let body = shape.text.clone().unwrap();
        let (texts, _) = super::shapes::lay_out_shape_text(&mut shaper, &shape, &body, per);
        texts
            .iter()
            .map(|(_, _, p)| f64::from(p.width()))
            .fold(0.0_f64, f64::max)
    };
    let frame_width = 6_000_000.0 * per;
    let frame_height = 1_000_000.0 * per;
    // Horizontal: lines are as wide as the frame lets them; vertical: they
    // run down it, so no longer than its height.
    assert!(widest(TextDirection::Horizontal) > frame_height * 2.0);
    assert!(
        widest(TextDirection::Down) <= frame_height,
        "{}",
        widest(TextDirection::Down)
    );
    assert!(widest(TextDirection::Up) <= frame_height);
    assert!(widest(TextDirection::Horizontal) <= frame_width);
}

#[test]
fn the_text_turns_about_the_text_rectangle() {
    use vello_cpu::kurbo::{Point, Rect};
    let frame = Rect::new(100.0, 100.0, 500.0, 300.0);
    let mut shape = Shape::new(Frame::new(100, 100, 400, 200), Geometry::Rect, Role::Shape);
    shape.text = Some(TextBody::default());
    let centre = Point::new(300.0, 200.0);
    let probe = Point::new(310.0, 200.0);
    let apply = |shape: &Shape| super::shapes::text_transform(shape, frame) * probe;
    // Not turned.
    assert!((apply(&shape) - probe).hypot() < 1e-9);
    // A vertical flip turns it half a turn.
    shape.flip_v = true;
    assert!((apply(&shape) - Point::new(290.0, 200.0)).hypot() < 1e-9);
    // A horizontal flip alone does not turn it (text is not mirrored).
    shape.flip_v = false;
    shape.flip_h = true;
    assert!((apply(&shape) - probe).hypot() < 1e-9);
    // Vertical text: a quarter turn clockwise (right becomes down), or the
    // other way.
    shape.flip_h = false;
    shape.text.as_mut().unwrap().direction = TextDirection::Down;
    let down = apply(&shape);
    assert!(
        (down - Point::new(centre.x, centre.y + 10.0)).hypot() < 1e-9,
        "{down:?}"
    );
    shape.text.as_mut().unwrap().direction = TextDirection::Up;
    let up = apply(&shape);
    assert!(
        (up - Point::new(centre.x, centre.y - 10.0)).hypot() < 1e-9,
        "{up:?}"
    );
    // Both: three quarters for `Down` plus the half turn.
    shape.flip_v = true;
    shape.text.as_mut().unwrap().direction = TextDirection::Down;
    let both = apply(&shape);
    assert!(
        (both - Point::new(centre.x, centre.y - 10.0)).hypot() < 1e-9,
        "{both:?}"
    );
}

#[test]
fn a_flip_mirrors_the_text_rectangle_with_the_shape() {
    let mut arrow = Shape::new(
        Frame::new(0, 0, 4_000_000, 2_000_000),
        Geometry::Other("rightArrow".to_owned()),
        Role::Shape,
    );
    let plain = super::shapes::text_insets(&arrow);
    // The text of a right arrow stops short of the head, on the right.
    assert!(plain[0] == 0.0 && plain[2] > 0.0, "{plain:?}");
    arrow.flip_h = true;
    let flipped = super::shapes::text_insets(&arrow);
    assert_eq!([flipped[0], flipped[2]], [plain[2], plain[0]]);
    assert_eq!([flipped[1], flipped[3]], [plain[1], plain[3]]);
    arrow.flip_h = false;
    arrow.flip_v = true;
    let upside = super::shapes::text_insets(&arrow);
    assert_eq!([upside[1], upside[3]], [plain[3], plain[1]]);
}

#[test]
fn the_gradient_command_sets_sorts_and_undoes() {
    let mut view = view_with(vec![filled(Fill::Solid(RED))]);
    assert!(!view.can_set_gradient() || view.shape_gradient().is_none());
    view.select_shape(0);
    assert!(view.can_set_gradient());
    assert_eq!(view.shape_gradient(), None);
    // Fewer than two stops, or a strange angle, change nothing.
    assert!(!view.set_gradient(&[(0.0, RED)], 0.0));
    assert!(!view.set_gradient(&[(0.0, RED), (1.0, BLUE)], f64::NAN));
    assert!(view.set_gradient(&[(1.5, BLUE), (0.0, RED), (f32::NAN, BLACK)], -90.0));
    let set = view.shape_gradient().unwrap();
    assert_eq!(set.stops, vec![(0.0, RED), (1.0, BLUE)]);
    assert_eq!(set.angle, 270.0);
    assert!(set.path.is_none() && set.rotate_with_shape);
    assert!(
        !view.set_gradient(&[(0.0, RED), (1.0, BLUE)], 270.0),
        "the same"
    );
    // It draws, and one undo gives the colour back.
    view.render();
    assert!(view.undo());
    assert_eq!(view.shape_gradient(), None);
    assert!(view.redo());
    assert!(view.shape_gradient().is_some());
    // Too many stops are cut.
    let many: Vec<(f32, [u8; 4])> = (0..40).map(|i| (i as f32 / 40.0, RED)).collect();
    assert!(view.set_gradient(&many, 0.0));
    assert_eq!(
        view.shape_gradient().unwrap().stops.len(),
        super::MAX_GRADIENT_STOPS
    );
}

#[test]
fn transparency_commands_keep_the_colours() {
    let mut line_shape = filled(Fill::Solid([10, 20, 30, 255]));
    line_shape.line = Some(Outline::new([1, 2, 3, 255], 12_700));
    let picture = filled(Fill::Picture(PictureFill::new(two_columns())));
    let mut view = view_with(vec![line_shape, picture]);
    view.select_shape(0);
    assert!(view.can_set_fill_alpha() && view.can_set_line_alpha());
    assert_eq!(view.fill_alpha(), Some(100.0));
    assert!(view.set_fill_alpha(50.0));
    assert!((view.fill_alpha().unwrap() - 50.0).abs() < 0.3);
    assert_eq!(
        view.presentation().slides[0].shapes[0].fill,
        Some(Fill::Solid([10, 20, 30, 128]))
    );
    assert!(!view.set_fill_alpha(50.0));
    assert!(!view.set_fill_alpha(f64::NAN));
    assert!(view.set_line_alpha(0.0));
    assert_eq!(view.line_alpha(), Some(0.0));
    assert_eq!(
        view.presentation().slides[0].shapes[0].line.unwrap().color,
        [1, 2, 3, 0]
    );
    // Clamped to 0 .. 100.
    assert!(view.set_fill_alpha(400.0));
    assert_eq!(view.fill_alpha(), Some(100.0));
    // A gradient gets it on every stop.
    assert!(view.set_gradient(&[(0.0, RED), (1.0, BLUE)], 0.0));
    assert!(view.set_fill_alpha(25.0));
    let stops = view.shape_gradient().unwrap().stops;
    assert!(stops.iter().all(|(_, c)| c[3] == 64));
    // A picture fill takes it too (the `alphaModFix` of its picture).
    view.select_shape(1);
    assert!(view.can_set_fill_alpha());
    assert!(view.set_fill_alpha(10.0));
    assert!((view.fill_alpha().unwrap() - 10.0).abs() < 0.5);
}

#[test]
fn arrowhead_sizes_change_only_the_ends_that_have_a_head() {
    let mut line = arrow_line(255, LineCap::Flat);
    line.line.as_mut().unwrap().head = None;
    let mut view = view_with(vec![line, filled(Fill::Solid(RED))]);
    view.select_shape(1);
    assert!(!view.can_set_arrow_size());
    assert!(!view.set_arrow_size(ArrowEnd::Both, ArrowSize::Small, ArrowSize::Small));
    view.select_shape(0);
    assert!(view.can_set_arrow_size());
    assert!(view.set_arrow_size(ArrowEnd::Both, ArrowSize::Small, ArrowSize::Medium));
    let (head, tail) = view.line_ends().unwrap();
    assert_eq!(head, None, "no head was there, none is made");
    let tail = tail.unwrap();
    assert_eq!(
        (tail.kind, tail.width, tail.length),
        (ArrowKind::Triangle, ArrowSize::Small, ArrowSize::Medium)
    );
    assert!(!view.set_arrow_size(ArrowEnd::Both, ArrowSize::Small, ArrowSize::Medium));
    // The head's own size is not touched by asking for the tail's.
    assert!(!view.set_arrow_size(ArrowEnd::Head, ArrowSize::Large, ArrowSize::Large));
    assert!(view.set_arrow_size(ArrowEnd::Tail, ArrowSize::Large, ArrowSize::Large));
    assert!(view.undo());
    assert_eq!(view.line_ends().unwrap().1.unwrap().width, ArrowSize::Small);
}
