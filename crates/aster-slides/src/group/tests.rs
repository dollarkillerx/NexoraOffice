use super::*;
use crate::{Geometry, Role};

fn shape(x: i64, y: i64, w: i64, h: i64) -> Shape {
    Shape::new(Frame::new(x, y, w, h), Geometry::Rect, Role::Shape)
}

fn slide(n: usize) -> Slide {
    let mut slide = Slide::default();
    for i in 0..n {
        slide.shapes.push(shape(i as i64 * 1000, 500, 800, 400));
    }
    slide
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 2.0
}

fn plain(frame: Frame, pose_turn: f64, fh: bool, fv: bool, child: Frame) -> Group {
    Group {
        id: 1,
        parent: None,
        pose: Pose {
            frame,
            rotation: pose_turn,
            flip_h: fh,
            flip_v: fv,
        },
        child_space: child,
        name: String::new(),
        source: None,
    }
}

#[test]
fn forward_and_inverse_undo_each_other_whatever_the_group_does() {
    for (rot, fh, fv) in [
        (0.0, false, false),
        (30.0, false, false),
        (90.0, true, false),
        (200.0, true, true),
        (45.0, false, true),
    ] {
        let group = plain(
            Frame::new(10_000, 20_000, 60_000, 30_000),
            rot,
            fh,
            fv,
            Frame::new(0, 0, 30_000, 30_000),
        );
        let child = Pose {
            frame: Frame::new(5_000, 4_000, 8_000, 6_000),
            rotation: 17.0,
            flip_h: true,
            flip_v: false,
        };
        let drawn = group.forward(&child);
        let back = group.inverse(&drawn);
        assert!(
            close(back.frame.x as f64, child.frame.x as f64),
            "{rot} {back:?}"
        );
        assert!(close(back.frame.y as f64, child.frame.y as f64));
        assert!(close(back.frame.width as f64, child.frame.width as f64));
        assert!(close(back.frame.height as f64, child.frame.height as f64));
        assert_eq!(back.flip_h, child.flip_h);
        assert_eq!(back.flip_v, child.flip_v);
        assert!(
            (back.rotation - child.rotation).abs() < 0.01,
            "{rot}: {back:?}"
        );
    }
}

#[test]
fn a_plain_group_scales_and_offsets_its_children() {
    let group = plain(
        Frame::new(1000, 2000, 2000, 1000),
        0.0,
        false,
        false,
        Frame::new(0, 0, 1000, 1000),
    );
    let at = group.forward(&Pose::new(Frame::new(500, 500, 100, 200)));
    assert_eq!(at.frame, Frame::new(2000, 2500, 200, 200));
}

#[test]
fn a_turned_group_turns_its_children_about_its_centre() {
    let group = plain(
        Frame::new(0, 0, 1000, 1000),
        90.0,
        false,
        false,
        Frame::new(0, 0, 1000, 1000),
    );
    // The top-left child goes to the top-right.
    let at = group.forward(&Pose::new(Frame::new(0, 0, 100, 100)));
    assert_eq!(at.frame.x + at.frame.width / 2, 950);
    assert_eq!(at.frame.y + at.frame.height / 2, 50);
    assert_eq!(at.rotation, 90.0);
}

#[test]
fn grouping_puts_the_shapes_together_and_ungrouping_takes_them_apart() {
    let mut s = slide(5);
    let id = s
        .group_objects(&[Object::Shape(1), Object::Shape(3)])
        .expect("two shapes group");
    let members = s.members(id);
    assert_eq!(members.len(), 2);
    assert_eq!(members[1] - members[0], 1);
    assert_eq!(members[1], 3);
    let g = s.group_at(id).unwrap();
    assert_eq!(g.pose.frame, Frame::new(1000, 500, 2800, 400));
    assert_eq!(g.child_space, g.pose.frame);
    assert!(g.source.is_none());
    let back = s.ungroup(id);
    assert_eq!(back.len(), 2);
    assert!(s.groups.is_empty());
    assert!(s.shapes.iter().all(|x| x.group.is_none()));
}

#[test]
fn groups_nest_and_a_group_can_be_in_a_group() {
    let mut s = slide(4);
    let inner = s
        .group_objects(&[Object::Shape(0), Object::Shape(1)])
        .unwrap();
    let outer = s
        .group_objects(&[Object::Group(inner), Object::Shape(2)])
        .unwrap();
    assert_eq!(s.group_at(inner).unwrap().parent, Some(outer));
    assert_eq!(s.members(outer).len(), 3);
    assert_eq!(s.outermost_group(0), Some(outer));
    assert_eq!(s.object_in(None, 0), Some(Object::Group(outer)));
    assert_eq!(s.object_in(Some(outer), 0), Some(Object::Group(inner)));
    assert_eq!(s.object_in(Some(inner), 0), Some(Object::Shape(0)));
    assert_eq!(s.object_in(Some(inner), 3), None);
    assert!(!s.can_group(&[Object::Shape(0), Object::Shape(3)]));
    assert!(s.can_group(&[Object::Group(outer), Object::Shape(3)]));
    let back = s.ungroup(outer);
    assert_eq!(back.len(), 2);
    assert_eq!(s.groups.len(), 1);
    assert_eq!(s.group_at(inner).unwrap().parent, None);
}

#[test]
fn placeholders_do_not_group() {
    let mut s = slide(3);
    s.shapes[1].placeholder = Some(crate::Placeholder {
        kind: "title".into(),
        idx: None,
    });
    s.shapes[1].role = Role::Title;
    assert!(!s.can_group(&[Object::Shape(0), Object::Shape(1)]));
    assert!(s.can_group(&[Object::Shape(0), Object::Shape(2)]));
    assert!(!s.can_group(&[Object::Shape(0)]));
}

#[test]
fn moving_scaling_and_turning_a_group_takes_its_shapes_along() {
    let mut s = slide(3);
    let id = s
        .group_objects(&[Object::Shape(0), Object::Shape(1)])
        .unwrap();
    let before = s.group_at(id).unwrap().pose;
    let mut moved = before;
    moved.frame.x += 5000;
    moved.frame.y += 100;
    s.transform_group(id, moved);
    assert_eq!(s.shapes[0].frame.x, 5000);
    assert_eq!(s.shapes[0].frame.y, 600);
    assert_eq!(s.shapes[1].frame.x, 6000);
    // Twice as wide: positions and widths double about the left edge.
    let mut wide = moved;
    wide.frame.width *= 2;
    s.transform_group(id, wide);
    assert_eq!(s.shapes[0].frame.width, 1600);
    assert_eq!(s.shapes[1].frame.x, 5000 + 2 * 1000 - 0);
    assert_eq!(s.group_at(id).unwrap().child_space, before.frame);
    // A quarter turn.
    let mut turned = wide;
    turned.rotation = 90.0;
    s.transform_group(id, turned);
    assert_eq!(s.shapes[0].rotation, 90.0);
    assert_eq!(s.shapes[1].rotation, 90.0);
    assert_eq!(s.group_at(id).unwrap().pose.rotation, 90.0);
    // And back: everything is where it was.
    s.transform_group(id, wide);
    assert_eq!(s.shapes[0].rotation, 0.0);
    assert!(
        close(s.shapes[1].frame.x as f64, 7000.0),
        "{:?}",
        s.shapes[1].frame
    );
}

#[test]
fn flipping_a_group_mirrors_its_shapes() {
    let mut s = slide(2);
    let id = s
        .group_objects(&[Object::Shape(0), Object::Shape(1)])
        .unwrap();
    let mut pose = s.group_at(id).unwrap().pose;
    pose.flip_h = true;
    s.transform_group(id, pose);
    assert!(s.shapes[0].frame.x > s.shapes[1].frame.x);
    assert!(s.shapes[0].flip_h && s.shapes[1].flip_h);
}

#[test]
fn several_objects_scale_together_about_a_corner() {
    let mut s = slide(3);
    let from = Pose::new(Frame::new(0, 500, 2800, 400));
    let to = Pose::new(Frame::new(0, 500, 5600, 800));
    s.remap_objects(
        &[Object::Shape(0), Object::Shape(1), Object::Shape(2)],
        &from,
        &to,
        true,
    );
    assert_eq!(s.shapes[1].frame, Frame::new(2000, 500, 1600, 800));
    assert_eq!(s.shapes[2].frame.x, 4000);
}

#[test]
fn order_moves_a_group_as_one_among_the_slides_objects() {
    let mut s = slide(5);
    let id = s
        .group_objects(&[Object::Shape(1), Object::Shape(2)])
        .unwrap();
    let moved = s.order_objects(&[Object::Group(id)], Order::Front).unwrap();
    assert_eq!(moved, vec![Object::Group(id)]);
    assert_eq!(s.members(id), vec![3, 4]);
    assert_eq!(s.shapes[0].frame.x, 0);
    assert_eq!(s.shapes[1].frame.x, 3000);
    assert_eq!(s.shapes[2].frame.x, 4000);
    assert!(
        s.order_objects(&[Object::Group(id)], Order::Front)
            .is_none()
    );
    s.order_objects(&[Object::Group(id)], Order::Backward)
        .unwrap();
    assert_eq!(s.members(id), vec![2, 3]);
    assert_eq!(s.shapes[4].frame.x, 4000);
    s.order_objects(&[Object::Group(id)], Order::Back).unwrap();
    assert_eq!(s.members(id), vec![0, 1]);
    s.order_objects(&[Object::Group(id)], Order::Forward)
        .unwrap();
    assert_eq!(s.members(id), vec![1, 2]);
}

#[test]
fn order_inside_a_group_keeps_to_the_group() {
    let mut s = slide(4);
    let id = s
        .group_objects(&[Object::Shape(0), Object::Shape(1), Object::Shape(2)])
        .unwrap();
    let moved = s.order_objects(&[Object::Shape(0)], Order::Front).unwrap();
    assert_eq!(moved, vec![Object::Shape(2)]);
    assert_eq!(s.members(id), vec![0, 1, 2]);
    assert_eq!(s.shapes[2].frame.x, 0);
    assert_eq!(s.shapes[3].frame.x, 3000);
    assert!(
        s.order_objects(&[Object::Shape(0), Object::Shape(3)], Order::Front)
            .is_none()
    );
}

#[test]
fn duplicating_a_group_makes_a_group_of_copies_and_deleting_cleans_up() {
    let mut s = slide(3);
    let id = s
        .group_objects(&[Object::Shape(0), Object::Shape(1)])
        .unwrap();
    let made = s.duplicate_objects(&[Object::Group(id)], 100, 100);
    assert_eq!(made.len(), 1);
    let Object::Group(copy) = made[0] else {
        panic!("a group")
    };
    assert_ne!(copy, id);
    assert_eq!(s.members(copy), vec![3, 4]);
    assert_eq!(s.shapes[3].frame.x, 100);
    assert_eq!(s.group_at(copy).unwrap().pose.frame.x, 100);
    assert!(s.shapes[3].source.is_none());
    assert!(s.delete_objects(&[Object::Group(copy)]));
    assert_eq!(s.groups.len(), 1);
    assert!(s.delete_objects(&[Object::Shape(0)]));
    assert_eq!(s.groups.len(), 1);
    assert!(s.delete_objects(&[Object::Shape(0)]));
    assert!(s.groups.is_empty());
}

#[test]
fn a_loop_of_groups_does_not_hang() {
    let mut s = slide(1);
    for (id, parent) in [(1, 2), (2, 1)] {
        s.groups.push(Group {
            id,
            parent: Some(parent),
            pose: Pose::default(),
            child_space: Frame::default(),
            name: String::new(),
            source: None,
        });
    }
    s.shapes[0].group = Some(1);
    assert!(s.group_chain(Some(1)).len() <= 2);
    assert_eq!(s.members(2), vec![0]);
}
