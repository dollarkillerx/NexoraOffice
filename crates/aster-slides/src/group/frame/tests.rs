use super::*;
use crate::{Geometry, Role};

fn shape(x: i64, y: i64, w: i64, h: i64) -> Shape {
    Shape::new(Frame::new(x, y, w, h), Geometry::Rect, Role::Shape)
}

fn four() -> (Slide, u32) {
    let mut slide = Slide::default();
    for i in 0..4 {
        slide
            .shapes
            .push(shape(i * 2000, 1000 + i * 100, 1500, 800));
    }
    slide.assign_uids();
    let id = slide
        .group_objects(&[Object::Shape(0), Object::Shape(1), Object::Shape(2)])
        .unwrap();
    (slide, id)
}

fn bounds_of(slide: &Slide, id: u32) -> (i64, i64, i64, i64) {
    let members = slide.members(id);
    let mut b = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
    for i in members {
        let f = slide.shapes[i].frame;
        b = (
            b.0.min(f.x),
            b.1.min(f.y),
            b.2.max(f.x + f.width),
            b.3.max(f.y + f.height),
        );
    }
    b
}

fn box_of(group: &Group) -> (i64, i64, i64, i64) {
    let f = group.pose.frame;
    (f.x, f.y, f.x + f.width, f.y + f.height)
}

#[test]
fn the_frame_follows_a_moved_member_and_nothing_moves() {
    let (mut slide, id) = four();
    let before = slide.clone();
    let drawn: Vec<Frame> = slide.shapes.iter().map(|s| s.frame).collect();
    slide.shapes[2].frame.x += 3000;
    slide.shapes[2].frame.y -= 700;
    slide.assign_uids();
    assert!(slide.settle_groups(&before));
    let group = slide.group_at(id).unwrap();
    assert_eq!(box_of(group), bounds_of(&slide, id));
    // Nobody else moved.
    for i in [0, 1, 3] {
        assert_eq!(slide.shapes[i].frame, drawn[i]);
    }
    assert_eq!(group.child_space, group.pose.frame);
}

#[test]
fn shrinking_a_member_shrinks_the_group_and_a_move_of_the_group_does_not_refit() {
    let (mut slide, id) = four();
    let before = slide.clone();
    slide.shapes[0].frame.width = 100;
    slide.shapes[1].frame.width = 100;
    slide.shapes[2].frame.width = 100;
    slide.settle_groups(&before);
    assert_eq!(box_of(slide.group_at(id).unwrap()), bounds_of(&slide, id));
    // The group moves: only its box does.
    let before = slide.clone();
    let mut pose = slide.group_at(id).unwrap().pose;
    pose.frame.x += 5000;
    slide.transform_group(id, pose);
    let child = slide.group_at(id).unwrap().child_space;
    assert!(!slide.settle_groups(&before));
    assert_eq!(slide.group_at(id).unwrap().child_space, child);
}

#[test]
fn a_scaled_group_keeps_its_scale() {
    let (mut slide, id) = four();
    // Scale the group by two about its top-left.
    let mut pose = slide.group_at(id).unwrap().pose;
    pose.frame.width *= 2;
    pose.frame.height *= 2;
    slide.transform_group(id, pose);
    let scale = |s: &Slide| {
        let g = s.group_at(id).unwrap();
        g.pose.frame.width as f64 / g.child_space.width as f64
    };
    assert!((scale(&slide) - 2.0).abs() < 1e-9);
    let before = slide.clone();
    let drawn: Vec<Frame> = slide.shapes.iter().map(|s| s.frame).collect();
    slide.shapes[1].frame.height += 2000;
    slide.settle_groups(&before);
    assert!((scale(&slide) - 2.0).abs() < 1e-3);
    for i in [0, 2, 3] {
        assert_eq!(slide.shapes[i].frame, drawn[i], "{i}");
    }
    assert_eq!(box_of(slide.group_at(id).unwrap()), bounds_of(&slide, id));
}

#[test]
fn a_turned_group_follows_without_moving_its_members() {
    let (mut slide, id) = four();
    let mut pose = slide.group_at(id).unwrap().pose;
    pose.rotation = 30.0;
    slide.transform_group(id, pose);
    let before = slide.clone();
    let drawn: Vec<(Frame, f64)> = slide.shapes.iter().map(|s| (s.frame, s.rotation)).collect();
    // A member moves by a vector in the slide.
    slide.shapes[2].frame.x += 4000;
    slide.settle_groups(&before);
    for i in [0, 1, 3] {
        let (f, r) = drawn[i];
        assert!((slide.shapes[i].frame.x - f.x).abs() <= 1, "{i}");
        assert!((slide.shapes[i].frame.y - f.y).abs() <= 1, "{i}");
        assert_eq!(slide.shapes[i].frame.width, f.width);
        assert!((slide.shapes[i].rotation - r).abs() < 1e-6);
    }
    let group = slide.group_at(id).unwrap();
    assert!((group.pose.rotation - 30.0).abs() < 1e-6);
    // Every member is inside the new box (in the group's own axes).
    for i in slide.members(id) {
        let inside = group.inverse(&Pose::of(&slide.shapes[i])).drawn_bounds();
        let c = group.child_space;
        assert!(inside.0 >= c.x as f64 - 2.0 && inside.2 <= (c.x + c.width) as f64 + 2.0);
        assert!(inside.1 >= c.y as f64 - 2.0 && inside.3 <= (c.y + c.height) as f64 + 2.0);
    }
}

#[test]
fn nested_groups_follow_up_the_chain() {
    let (mut slide, inner) = four();
    // The inner group and shape 3 in an outer one.
    let outer = slide
        .group_objects(&[Object::Group(inner), Object::Shape(3)])
        .unwrap();
    let outer_box = box_of(slide.group_at(outer).unwrap());
    let before = slide.clone();
    // A member of the inner group moves far to the right.
    let index = slide.members(inner)[0];
    slide.shapes[index].frame.x += 20_000;
    slide.settle_groups(&before);
    assert_eq!(
        box_of(slide.group_at(inner).unwrap()),
        bounds_of(&slide, inner)
    );
    let now = box_of(slide.group_at(outer).unwrap());
    assert_eq!(now, bounds_of(&slide, outer));
    assert_ne!(now, outer_box);
}

#[test]
fn a_group_left_with_one_member_is_dissolved() {
    let mut slide = Slide::default();
    slide.shapes.push(shape(0, 0, 100, 100));
    slide.shapes.push(shape(500, 0, 100, 100));
    slide.assign_uids();
    let id = slide
        .group_objects(&[Object::Shape(0), Object::Shape(1)])
        .unwrap();
    let before = slide.clone();
    slide.shapes.remove(1);
    slide.tidy_groups();
    assert!(slide.settle_groups(&before));
    assert!(slide.group_at(id).is_none());
    assert_eq!(slide.shapes[0].group, None);
    // A group that had one member to begin with is left alone.
    let mut lone = before.clone();
    lone.shapes.remove(1);
    lone.tidy_groups();
    let again = lone.clone();
    assert!(!lone.settle_groups(&again));
    assert!(lone.group_at(id).is_some());
}

#[test]
fn a_group_with_empty_bounds_is_left_alone() {
    let (mut slide, id) = four();
    let before = slide.clone();
    for i in slide.members(id) {
        slide.shapes[i].frame = Frame::new(0, 0, 0, 0);
    }
    slide.settle_groups(&before);
    assert!(slide.group_at(id).unwrap().child_space.width > 0);
}
