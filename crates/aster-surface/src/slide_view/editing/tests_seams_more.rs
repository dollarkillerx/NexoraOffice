//! More seams: looks with the new fills and shadows, animations of groups,
//! and the click target of connectors.

use std::sync::Arc;

use aster_slides::{Fill, Frame, Geometry, Object, Outline, PictureFill, PictureMode, Role, Shape};

use super::tests_seams::{shapes, with_group};
use crate::slide_view::{AnimationScope, SlideView};

fn picture_fill() -> Fill {
    Fill::Picture(PictureFill {
        image: Arc::from(vec![0u8; 4]),
        crop: [0.0; 4],
        mode: PictureMode::Stretch { insets: [0.0; 4] },
        alpha: 1.0,
    })
}

#[test]
fn a_gradient_and_a_shadow_are_part_of_a_look_and_a_picture_fill_is_not() {
    use aster_slides::Shadow;
    let (mut view, a, _) = with_group();
    let shadow = Shadow {
        color: [0, 0, 0, 128],
        blur: 40_000,
        distance: 30_000,
        direction: 45.0,
        rotate_with_shape: false,
    };
    let index = view.current();
    {
        let slide = &mut Arc::make_mut(&mut view.presentation).slides[index];
        slide.shapes[a + 2].fill = Some(Fill::linear(
            vec![(0.0, [255, 0, 0, 255]), (1.0, [0, 0, 255, 255])],
            30.0,
        ));
        slide.shapes[a + 2].shadow = Some(shadow);
        slide.shapes[a + 3].fill = Some(picture_fill());
    }
    view.select_shapes(&[a + 2]);
    let look = view.copy_look().unwrap();
    view.select_shapes(&[a + 3]);
    // The picture fill of the target is replaced by the gradient, and the
    // shadow comes along.
    assert!(view.paste_look(&look));
    assert!(matches!(shapes(&view)[a + 3].fill, Some(Fill::Gradient(_))));
    assert_eq!(shapes(&view)[a + 3].shadow, Some(shadow));
    // A look taken from a picture fill carries no fill: the target keeps its
    // own.
    let index = view.current();
    Arc::make_mut(&mut view.presentation).slides[index].shapes[a + 3].fill = Some(picture_fill());
    view.select_shapes(&[a + 3]);
    let look = view.copy_look().unwrap();
    assert_eq!(look.shape.as_ref().unwrap().fill, None);
    view.select_shapes(&[a + 2]);
    let before = shapes(&view)[a + 2].fill.clone();
    view.paste_look(&look);
    assert_eq!(shapes(&view)[a + 2].fill, before);
}

#[test]
fn animations_of_a_selected_group_can_be_taken_away() {
    use aster_slides::show::{Effect, EffectClass, Start, Step};
    use aster_slides::{Group, GroupSource};
    let (mut view, _, id) = with_group();
    let index = view.current();
    {
        let slide = &mut Arc::make_mut(&mut view.presentation).slides[index];
        let group: &mut Group = slide.groups.iter_mut().find(|g| g.id == id).unwrap();
        group.source = Some(GroupSource {
            id: 20,
            ..Default::default()
        });
        slide.animation = vec![Step {
            effects: vec![Effect {
                shape: 20,
                paragraphs: None,
                class: EffectClass::Entrance,
                preset: 10,
                subtype: 0,
                start: Start::OnClick,
                delay_ms: 0,
                duration_ms: 500,
                ..Default::default()
            }],
            auto: false,
        }];
    }
    view.select_objects(&[Object::Group(id)]);
    assert!(view.has_animations(AnimationScope::SelectedShapes));
    assert!(view.has_animations(AnimationScope::Slide));
    assert!(view.remove_animations(AnimationScope::SelectedShapes));
    assert!(!view.has_animations(AnimationScope::Slide));
    assert!(view.undo());
    assert!(view.has_animations(AnimationScope::SelectedShapes));
}

fn connector(name: &str) -> Shape {
    let mut shape = Shape::new(
        Frame::new(3_000_000, 2_000_000, 2_000_000, 1_000_000),
        Geometry::Other(name.to_owned()),
        Role::Shape,
    );
    shape.fill = None;
    shape.line = Some(Outline::default());
    shape
}

#[test]
fn a_bent_connector_is_hit_along_its_line_and_not_in_its_frame() {
    use vello_cpu::kurbo::Point;
    let (mut view, a, _) = with_group();
    let index = view.current();
    {
        let slide = &mut Arc::make_mut(&mut view.presentation).slides[index];
        slide.shapes.truncate(a);
        slide.groups.clear();
        slide.shapes.push(connector("bentConnector3"));
        slide.shapes.push(connector("curvedConnector3"));
        slide.shapes[a + 1].frame.y = 5_000_000;
    }
    view.forget(None);
    view.render();
    let at = |view: &SlideView, x: i64, y: i64| {
        let (page, per) = view.page();
        Point::new(page.x0 + x as f64 * per, page.y0 + y as f64 * per)
    };
    // On the top run of the elbow, but not at the empty bottom left of the
    // frame; the far corner is on the line.
    assert_eq!(view.shape_at(at(&view, 3_300_000, 2_000_000)), Some(a));
    assert_eq!(view.shape_at(at(&view, 3_300_000, 3_000_000)), None);
    assert_eq!(view.shape_at(at(&view, 4_000_000, 2_500_000)), Some(a));
    assert_eq!(view.shape_at(at(&view, 4_700_000, 3_000_000)), Some(a));
    // The curved one: its middle is on the line, the empty corner is not.
    assert_eq!(view.shape_at(at(&view, 4_000_000, 5_500_000)), Some(a + 1));
    assert_eq!(view.shape_at(at(&view, 3_050_000, 6_000_000)), None);
    // Flipped upside down, the line is where the mirror image is.
    Arc::make_mut(&mut view.presentation).slides[index].shapes[a].flip_v = true;
    assert_eq!(view.shape_at(at(&view, 3_300_000, 3_000_000)), Some(a));
    assert_eq!(view.shape_at(at(&view, 3_300_000, 2_000_000)), None);
}
