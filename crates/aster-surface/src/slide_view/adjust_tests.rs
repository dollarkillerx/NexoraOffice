//! Tests of the preset shapes in the view: inserting every kind, how
//! they draw, connectors, the text rectangle of custom geometry and the
//! adjust values.

use std::sync::Arc;

use aster_slides::{Fill, Frame, Geometry, Presentation, Role, Shape, Slide};

use super::SlideView;
use super::editing::NewShape;

const RED: [u8; 4] = [0xFF, 0, 0, 0xFF];

fn empty_view() -> SlideView {
    let mut view = SlideView::new(Arc::new(Presentation {
        slides: vec![Slide::default()],
        ..Presentation::default()
    }));
    view.resize(1600, 1000, 1.0);
    view.render();
    view
}

fn last(view: &SlideView) -> Shape {
    view.presentation().slides[0].shapes.last().unwrap().clone()
}

#[test]
fn every_preset_can_be_inserted_and_drawn() {
    let mut view = empty_view();
    let names = aster_shapes::preset_names();
    for name in &names {
        assert!(view.insert_shape(NewShape::Preset(name)), "{name}");
    }
    assert_eq!(view.presentation().slides[0].shapes.len(), names.len());
    // Drawing every one of them at once neither panics nor hangs.
    view.render();
    assert!(!view.insert_shape(NewShape::Preset("noSuchShape")));
    assert_eq!(view.presentation().slides[0].shapes.len(), names.len());
}

#[test]
fn connectors_are_lines_and_areas_take_text() {
    let mut view = empty_view();
    assert!(view.insert_shape(NewShape::Preset("bentConnector3")));
    let elbow = last(&view);
    assert!(elbow.fill.is_none() && elbow.text.is_none() && elbow.line.is_some());
    assert!(elbow.geometry.is_line() && !elbow.takes_text());
    assert!(view.insert_shape(NewShape::Preset("straightConnector1")));
    assert_eq!(last(&view).geometry, Geometry::Line);
    assert!(view.insert_shape(NewShape::Preset("star5")));
    let star = last(&view);
    assert!(star.fill.is_some() && star.text.is_some() && star.takes_text());
}

#[test]
fn a_star_is_a_star_and_not_its_frame() {
    let mut shape = Shape::new(
        Frame::new(2_000_000, 2_000_000, 4_000_000, 4_000_000),
        Geometry::Other("star4".to_owned()),
        Role::Shape,
    );
    shape.fill = Some(Fill::Solid(RED));
    let mut view = SlideView::new(Arc::new(Presentation {
        slides: vec![Slide {
            shapes: vec![shape],
            ..Slide::default()
        }],
        ..Presentation::default()
    }));
    view.resize(1600, 1000, 1.0);
    let page = view.page_rect();
    let per = page.width() / view.presentation.size.0 as f64;
    let (width, _, _) = view.size();
    let data = view.render().data_as_u8_slice().to_vec();
    let at = |x: i64, y: i64| {
        let (px, py) = (page.x0 + x as f64 * per, page.y0 + y as f64 * per);
        let i = (py as usize * usize::from(width) + px as usize) * 4;
        data[i] > 200 && data[i + 1] < 60
    };
    // The middle is painted, the corner of the frame is not.
    assert!(at(4_000_000, 4_000_000));
    assert!(!at(2_150_000, 2_150_000));
}

#[test]
fn custom_geometry_text_goes_in_its_rectangle() {
    let mut shape = Shape::new(
        Frame::new(0, 0, 1_000_000, 500_000),
        Geometry::Other("custom".to_owned()),
        Role::Shape,
    );
    assert_eq!(super::shapes::text_insets(&shape), [0.0; 4]);
    shape.geometry = Geometry::Custom(Arc::new(vec![aster_slides::CustomPath {
        w: 10.0,
        h: 10.0,
        cmds: vec![aster_shapes::Cmd::Move((0.0, 0.0))],
        fill: true,
        stroke: true,
    }]));
    shape.text_rect = Some([0.1, 0.2, 0.9, 0.6]);
    let [l, t, r, b] = super::shapes::text_insets(&shape);
    assert!((l - 100_000.0).abs() < 1e-6 && (t - 100_000.0).abs() < 1e-6);
    assert!((r - 100_000.0).abs() < 1e-6 && (b - 200_000.0).abs() < 1e-6);
}

#[test]
fn adjust_values_are_read_and_set_in_one_step() {
    let mut view = empty_view();
    assert!(!view.can_adjust());
    assert!(view.insert_shape(NewShape::Preset("star8")));
    assert!(view.can_adjust());
    let values = view.shape_adjust().unwrap();
    assert_eq!(values.len(), 1);
    let (spec, now) = &values[0];
    assert_eq!(
        (spec.name.as_str(), spec.default, *now),
        ("adj", 37_500.0, 37_500.0)
    );
    // Set; held to the range; the default takes the value out.
    assert!(view.set_adjust("adj", 20_000.0));
    assert_eq!(last(&view).adjust, vec![("adj".to_owned(), 20_000.0)]);
    assert!(!view.set_adjust("adj", 20_000.0), "no change, no step");
    assert!(view.set_adjust("adj", 9e9));
    assert_eq!(last(&view).adjust, vec![("adj".to_owned(), 50_000.0)]);
    assert!(!view.set_adjust("nope", 1.0) && !view.set_adjust("adj", f64::NAN));
    assert!(view.set_adjust("adj", 37_500.0));
    assert!(last(&view).adjust.is_empty());
    // Each is a step of undo.
    assert!(view.undo());
    assert_eq!(last(&view).adjust, vec![("adj".to_owned(), 50_000.0)]);
    assert!(view.undo() && view.undo());
    assert!(last(&view).adjust.is_empty());
    assert!(view.redo());
    assert_eq!(last(&view).adjust, vec![("adj".to_owned(), 20_000.0)]);
}

#[test]
fn several_adjust_values_are_set_in_one_step() {
    let mut view = empty_view();
    // A callout with a tail: several values.
    assert!(view.insert_shape(NewShape::Preset("wedgeRoundRectCallout")));
    let names: Vec<String> = view
        .shape_adjust()
        .unwrap()
        .into_iter()
        .map(|(spec, _)| spec.name)
        .collect();
    assert!(names.len() >= 2, "{names:?}");
    let set = vec![(names[0].clone(), 10_000.0), (names[1].clone(), 20_000.0)];
    assert!(view.set_adjusts(&set));
    let now = last(&view).adjust;
    assert!(now.contains(&set[0]) && now.contains(&set[1]), "{now:?}");
    // The same again changes nothing; a bad name or number refuses the lot.
    assert!(!view.set_adjusts(&set));
    assert!(!view.set_adjusts(&[(names[0].clone(), 1.0), ("nope".to_owned(), 1.0)]));
    assert!(!view.set_adjusts(&[(names[0].clone(), f64::NAN)]));
    assert!(!view.set_adjusts(&[]));
    assert_eq!(last(&view).adjust, now);
    // One undo takes both back.
    assert!(view.undo());
    assert!(last(&view).adjust.is_empty());
    assert!(view.redo());
    assert_eq!(last(&view).adjust, now);
}

#[test]
fn shapes_without_adjust_values_refuse() {
    let mut view = empty_view();
    assert!(view.insert_shape(NewShape::Rect));
    assert!(!view.can_adjust() && view.shape_adjust().is_none());
    assert!(!view.set_adjust("adj", 1.0));
    assert!(view.insert_shape(NewShape::Preset("bentConnector3")));
    assert!(view.can_adjust());
    assert!(view.set_adjust("adj1", 80_000.0));
}
