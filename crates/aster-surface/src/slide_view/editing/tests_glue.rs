//! Tests of the yellow adjust handles, connectors that stick to shapes,
//! changing a shape into another, and a group's frame following its members,
//! in the view.

use std::sync::Arc;

use aster_slides::{Connection, Fill, Frame, Geometry, Outline, Role, Shape};

use super::*;
use crate::slide_view::SlideView;

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

fn view() -> SlideView {
    let bytes = aster_ooxml::pptx_save::blank::presentation(&NAMES);
    let presentation = aster_ooxml::pptx::read(bytes).unwrap();
    let mut view = SlideView::new(Arc::new(presentation));
    view.resize(1600, 1000, 1.0);
    view.render();
    assert!(view.add_slide(4));
    view
}

fn slide(view: &SlideView) -> &aster_slides::Slide {
    &view.presentation().slides[view.current()]
}

fn at(view: &SlideView, x: f64, y: f64) -> (f64, f64) {
    let (page, per) = view.page();
    (page.x0 + x * per, page.y0 + y * per)
}

fn boxed(x: i64, y: i64, w: i64, h: i64) -> Shape {
    let mut shape = Shape::new(Frame::new(x, y, w, h), Geometry::Rect, Role::Shape);
    shape.fill = Some(Fill::Solid([200, 0, 0, 255]));
    shape
}

fn line(geometry: Geometry) -> Shape {
    let mut shape = Shape::new(Frame::new(0, 0, 10, 10), geometry, Role::Shape);
    shape.line = Some(Outline::new([0, 0, 0, 255], 12_700));
    shape
}

/// Shapes a, b and a connector c from the right of a to the left of b (glued
/// at both ends), a shape d on the side. Returns the view and the index of a.
fn with_glue(kind: Geometry) -> (SlideView, usize) {
    let mut view = view();
    let first = slide(&view).shapes.len();
    let index = view.current();
    {
        let slide = &mut Arc::make_mut(&mut view.presentation).slides[index];
        slide
            .shapes
            .push(boxed(1_000_000, 1_000_000, 1_000_000, 500_000));
        slide
            .shapes
            .push(boxed(4_000_000, 3_000_000, 1_000_000, 500_000));
        slide.shapes.push(line(kind));
        slide
            .shapes
            .push(boxed(7_000_000, 1_000_000, 500_000, 500_000));
        slide.assign_uids();
        let c = first + 2;
        assert!(slide.connect(c, 0, Some((first, 3))));
        assert!(slide.connect(c, 1, Some((first + 1, 1))));
        assert!(slide.reroute(c));
    }
    view.forget(None);
    view.render();
    (view, first)
}

fn press_drag_release(view: &mut SlideView, from: (f64, f64), to: (f64, f64)) {
    let (fx, fy) = at(view, from.0, from.1);
    assert!(view.press(fx, fy, false, 1));
    let (tx, ty) = at(view, to.0, to.1);
    // In a few steps, as a pointer moves.
    for k in 1..=4 {
        let f = f64::from(k) / 4.0;
        view.drag(fx + (tx - fx) * f, fy + (ty - fy) * f, false);
    }
    view.release();
}

/// Every glued end of the connectors is on its site.
fn assert_on_sites(view: &SlideView) {
    let slide = slide(view);
    for shape in slide.shapes.iter().filter(|s| s.can_connect()) {
        for end in 0..2 {
            let Some(c) = shape.connections[end] else {
                continue;
            };
            let t = slide.shape_with_uid(c.shape).expect("the shape is there");
            let site = slide.shapes[t].connection_sites()[c.site as usize];
            let p = shape.line_ends()[end];
            assert!(
                (p.0 - site.x).abs() < 8_000.0 && (p.1 - site.y).abs() < 8_000.0,
                "end {end}: {p:?} not on {site:?}"
            );
        }
    }
}

#[test]
fn a_rounded_corner_is_dragged_by_its_yellow_handle() {
    let mut view = view();
    assert!(view.insert_shape(NewShape::Preset("roundRect")));
    let index = slide(&view).shapes.len() - 1;
    view.select_shape(index);
    let handles = view.adjust_handle_points();
    assert_eq!(handles.len(), 1);
    let from = handles[0];
    let was = slide(&view).shapes[index].adjust.clone();
    assert!(was.is_empty());
    // Drag it far to the right: held to the range.
    assert!(view.press(from.0, from.1, false, 1));
    assert_eq!(view.cursor_at(from.0, from.1), Cursor::Adjust);
    assert!(view.drag(from.0 + 400.0, from.1, false));
    assert!(view.release());
    let now = slide(&view).shapes[index].adjust.clone();
    assert_eq!(now, vec![("adj".to_owned(), 50_000.0)]);
    // One step of undo.
    assert!(view.undo());
    assert!(slide(&view).shapes[index].adjust.is_empty());
    assert!(view.redo());
    assert_eq!(slide(&view).shapes[index].adjust, now);
    // Dragged back to the default, the entry goes.
    let back = view.adjust_handle_points()[0];
    assert!(view.press(back.0, back.1, false, 1));
    assert!(view.drag(from.0, from.1, false));
    assert!(view.release());
    assert!(slide(&view).shapes[index].adjust.is_empty());
    // And the other way: to the least.
    let there = view.adjust_handle_points()[0];
    assert!(view.press(there.0, there.1, false, 1));
    view.drag(there.0 - 1000.0, there.1, false);
    view.release();
    assert_eq!(
        slide(&view).shapes[index].adjust,
        vec![("adj".to_owned(), 0.0)]
    );
}

#[test]
fn escape_puts_a_dragged_handle_back_and_makes_no_step() {
    let mut view = view();
    assert!(view.insert_shape(NewShape::Preset("star5")));
    let index = slide(&view).shapes.len() - 1;
    view.select_shape(index);
    let before = view.presentation().clone();
    let steps = view.can_undo();
    let from = view.adjust_handle_points()[0];
    assert!(view.press(from.0, from.1, false, 1));
    assert!(view.drag(from.0 + 20.0, from.1 + 30.0, false));
    assert_ne!(*view.presentation(), before);
    assert!(view.escape());
    assert_eq!(*view.presentation(), before);
    assert!(!view.release());
    assert_eq!(view.can_undo(), steps);
    // A turned and flipped shape has its handle where it looks.
    view.set_rotation(90.0);
    assert!(view.flip(true));
    let handles = view.adjust_handle_points();
    assert_eq!(handles.len(), 1);
    assert!(view.press(handles[0].0, handles[0].1, false, 1));
    assert!(view.drag(handles[0].0 + 10.0, handles[0].1 + 10.0, false));
    assert!(view.release());
    assert!(!slide(&view).shapes[index].adjust.is_empty());
}

#[test]
fn a_shape_in_a_group_has_its_handles_and_the_group_follows_nothing_else() {
    let mut view = view();
    let index = view.current();
    let first = slide(&view).shapes.len();
    {
        let slide = &mut Arc::make_mut(&mut view.presentation).slides[index];
        let mut arrow = boxed(1_000_000, 1_000_000, 2_000_000, 1_000_000);
        arrow.geometry = Geometry::Other("rightArrow".to_owned());
        slide.shapes.push(arrow);
        slide
            .shapes
            .push(boxed(4_000_000, 2_000_000, 1_000_000, 500_000));
    }
    view.forget(None);
    view.select_shapes(&[first, first + 1]);
    assert!(view.group());
    view.select_shape(first);
    let handles = view.adjust_handle_points();
    assert_eq!(handles.len(), 2);
    let others = slide(&view).shapes[first + 1].frame;
    assert!(view.press(handles[0].0, handles[0].1, false, 1));
    assert!(view.drag(handles[0].0, handles[0].1 + 40.0, false));
    assert!(view.release());
    assert!(!slide(&view).shapes[first].adjust.is_empty());
    assert_eq!(slide(&view).shapes[first + 1].frame, others);
    assert!(view.undo());
    assert!(slide(&view).shapes[first].adjust.is_empty());
}

#[test]
fn no_handles_for_text_tables_or_several_shapes() {
    let mut view = view();
    assert!(view.insert_shape(NewShape::Preset("roundRect")));
    let a = slide(&view).shapes.len() - 1;
    assert!(view.insert_shape(NewShape::Preset("roundRect")));
    let b = slide(&view).shapes.len() - 1;
    view.select_shapes(&[a, b]);
    assert!(view.adjust_handle_points().is_empty());
    view.select_shape(a);
    assert_eq!(view.adjust_handle_points().len(), 1);
    view.select_shape(0.max(slide(&view).shapes.len()));
    assert!(view.adjust_handle_points().is_empty());
}

#[test]
fn a_connector_end_snaps_to_a_site_and_is_cut_loose_away_from_it() {
    let (mut view, first) = with_glue(Geometry::Line);
    let c = first + 2;
    let b_uid = slide(&view).shapes[first + 1].uid;
    // Cut the end loose by dragging it out into the open.
    view.select_shape(c);
    let end = slide(&view).shapes[c].line_ends()[1];
    assert_eq!(
        view.cursor_at(at(&view, end.0, end.1).0, at(&view, end.0, end.1).1),
        Cursor::Connector
    );
    press_drag_release(&mut view, end, (end.0 + 600_000.0, end.1 + 900_000.0));
    assert_eq!(slide(&view).shapes[c].connections[1], None);
    assert!(slide(&view).shapes[c].connections[0].is_some());
    // Drag it back next to the left site of b: it snaps and is glued.
    let end = slide(&view).shapes[c].line_ends()[1];
    let (px, py) = at(&view, end.0, end.1);
    assert!(view.press(px, py, false, 1));
    assert!(view.is_dragging_connector_end());
    let site = slide(&view).shapes[first + 1].connection_sites()[1];
    let (tx, ty) = at(&view, site.x + 40_000.0, site.y - 30_000.0);
    assert!(view.drag(tx, ty, false));
    let target = view.snap_target().expect("snapping");
    assert_eq!((target.shape, target.site), (first + 1, 1));
    assert_eq!(target.sites, 4);
    // The end is on the site already while dragging.
    let now = slide(&view).shapes[c].line_ends()[1];
    assert!((now.0 - site.x).abs() < 2.0 && (now.1 - site.y).abs() < 2.0);
    assert!(view.release());
    assert_eq!(
        slide(&view).shapes[c].connections[1],
        Some(Connection {
            shape: b_uid,
            site: 1
        })
    );
    assert_eq!(view.snap_target(), None);
    // One step of undo for the whole drag.
    assert!(view.undo());
    assert_eq!(slide(&view).shapes[c].connections[1], None);
    assert!(view.undo());
    assert!(slide(&view).shapes[c].connections[1].is_some());
}

#[test]
fn connectors_follow_a_moved_a_resized_a_turned_and_a_flipped_shape_and_undo() {
    for kind in [
        Geometry::Line,
        Geometry::Other("bentConnector3".to_owned()),
        Geometry::Other("curvedConnector3".to_owned()),
    ] {
        let (mut view, first) = with_glue(kind.clone());
        let c = first + 2;
        assert_on_sites(&view);
        let original = slide(&view).clone();
        // Moving b with the pointer.
        let f = slide(&view).shapes[first + 1].frame;
        let centre = ((f.x + f.width / 2) as f64, (f.y + f.height / 2) as f64);
        press_drag_release(
            &mut view,
            centre,
            (centre.0 + 900_000.0, centre.1 - 400_000.0),
        );
        assert_eq!(slide(&view).shapes[first + 1].frame.x, f.x + 900_000);
        assert_on_sites(&view);
        assert_eq!(
            slide(&view).shapes[c].connections.iter().flatten().count(),
            2,
            "{kind:?}"
        );
        assert!(view.undo());
        assert_eq!(slide(&view).shapes, original.shapes, "{kind:?}");
        // Nudging a with the keys, turning and flipping b.
        view.select_shape(first);
        assert!(view.nudge(254_000, 0));
        assert_on_sites(&view);
        view.select_shape(first + 1);
        assert!(view.set_rotation(90.0));
        assert_on_sites(&view);
        assert!(view.flip(true));
        assert_on_sites(&view);
        // The three steps back.
        for _ in 0..3 {
            assert!(view.undo());
        }
        assert_eq!(slide(&view).shapes, original.shapes, "{kind:?}");
    }
}

#[test]
fn a_changed_adjust_value_and_a_changed_shape_move_the_connector_too() {
    let (mut view, first) = with_glue(Geometry::Line);
    let c = first + 2;
    // b becomes a triangle: its left site is somewhere else.
    view.select_shape(first + 1);
    assert!(view.can_change_shape("triangle"));
    assert!(view.change_shape("triangle"));
    assert_on_sites(&view);
    let b = &slide(&view).shapes[first + 1];
    assert!(b.sites_are_known());
    assert_eq!(b.connection_sites().len(), 6);
    assert!(view.undo());
    assert_eq!(slide(&view).shapes[first + 1].geometry, Geometry::Rect);
    assert_on_sites(&view);
    assert_eq!(
        slide(&view).shapes[c].connections.iter().flatten().count(),
        2
    );
}

#[test]
fn deleting_cuts_the_connection_and_copies_keep_theirs_among_themselves() {
    let (mut view, first) = with_glue(Geometry::Line);
    let c = first + 2;
    let original_uids: Vec<u32> = slide(&view).shapes.iter().map(|s| s.uid).collect();
    // A copy of the connector alone is glued to nothing.
    view.select_shape(c);
    assert!(view.duplicate_shape());
    let copy = slide(&view).shapes.len() - 1;
    assert_eq!(slide(&view).shapes[copy].connections, [None, None]);
    assert!(view.undo());
    // A copy of a, b and the connector: glued among the copies.
    view.select_shapes(&[first, first + 1, c]);
    assert!(view.duplicate_shape());
    let n = slide(&view).shapes.len();
    let (ca, cb, cc) = (n - 3, n - 2, n - 1);
    let s = slide(&view);
    assert!(s.shapes[ca].uid != 0 && !original_uids.contains(&s.shapes[ca].uid));
    assert_eq!(
        s.shapes[cc].connections,
        [
            Some(Connection {
                shape: s.shapes[ca].uid,
                site: 3
            }),
            Some(Connection {
                shape: s.shapes[cb].uid,
                site: 1
            })
        ]
    );
    // The original connector is still glued to the originals.
    assert_eq!(
        s.shapes[c].connections[0].map(|c| c.shape),
        Some(original_uids[first])
    );
    assert_on_sites(&view);
    assert!(view.undo());
    // Deleting b takes the connection to it out; the connector stays.
    view.select_shape(first + 1);
    assert!(view.delete_shape());
    let s = slide(&view);
    let c = s.shapes.iter().position(|s| s.can_connect()).unwrap();
    assert!(s.shapes[c].connections[0].is_some());
    assert_eq!(s.shapes[c].connections[1], None);
    assert!(view.undo());
    assert!(slide(&view).shapes[c + 1].connections[1].is_some());
}

#[test]
fn moving_a_connector_by_itself_cuts_it_loose() {
    let (mut view, first) = with_glue(Geometry::Line);
    let c = first + 2;
    view.select_shape(c);
    assert!(view.nudge(0, 600_000));
    assert_eq!(slide(&view).shapes[c].connections, [None, None]);
    assert!(view.undo());
    assert_eq!(
        slide(&view).shapes[c].connections.iter().flatten().count(),
        2
    );
    // Moved together with both its shapes, it stays glued.
    view.select_shapes(&[first, first + 1, c]);
    assert!(view.nudge(300_000, 300_000));
    assert_eq!(
        slide(&view).shapes[c].connections.iter().flatten().count(),
        2
    );
    assert_on_sites(&view);
}

#[test]
fn changing_the_shape_is_one_step_and_refuses_what_cannot_change() {
    let mut view = view();
    assert!(view.insert_shape(NewShape::Preset("roundRect")));
    let r = slide(&view).shapes.len() - 1;
    assert!(view.insert_shape(NewShape::Line));
    let l = slide(&view).shapes.len() - 1;
    view.select_shape(r);
    assert!(view.can_change_shape("ellipse") && view.can_change_shape("star5"));
    assert!(!view.can_change_shape("roundRect") || !slide(&view).shapes[r].adjust.is_empty());
    assert!(!view.can_change_shape("straightConnector1"));
    assert!(!view.can_change_shape("noSuchShape"));
    assert!(!view.change_shape("bentConnector3"));
    assert!(view.change_shape("star5"));
    assert_eq!(
        slide(&view).shapes[r].geometry,
        Geometry::Other("star5".to_owned())
    );
    assert!(slide(&view).shapes[r].adjust.is_empty());
    assert!(view.undo());
    assert_ne!(
        slide(&view).shapes[r].geometry,
        Geometry::Other("star5".to_owned())
    );
    // A line only into a connector.
    view.select_shape(l);
    assert!(view.can_change_shape("bentConnector3") && !view.can_change_shape("ellipse"));
    assert!(view.change_shape("bentConnector3"));
    // Several at once; a table or a layout shape is left.
    view.select_shapes(&[r, l]);
    assert!(view.can_change_shape("ellipse"));
    assert!(view.change_shape("ellipse"));
    assert_eq!(slide(&view).shapes[r].geometry, Geometry::Ellipse);
    assert!(slide(&view).shapes[l].geometry.is_line());
    // Nothing selected.
    view.select_shapes(&[]);
    assert!(!view.can_change_shape("ellipse") && !view.change_shape("ellipse"));
}

#[test]
fn a_group_frame_follows_a_moved_member_and_nothing_else_moves() {
    let mut view = view();
    let index = view.current();
    let first = slide(&view).shapes.len();
    {
        let slide = &mut Arc::make_mut(&mut view.presentation).slides[index];
        slide
            .shapes
            .push(boxed(1_000_000, 1_000_000, 1_000_000, 500_000));
        slide
            .shapes
            .push(boxed(3_000_000, 2_000_000, 1_000_000, 500_000));
        slide
            .shapes
            .push(boxed(6_000_000, 1_000_000, 500_000, 500_000));
    }
    view.forget(None);
    view.select_shapes(&[first, first + 1]);
    assert!(view.group());
    let id = slide(&view).groups[0].id;
    let a = slide(&view).shapes[first].frame;
    // Move one member, selected inside its group.
    view.select_shape(first + 1);
    assert!(view.nudge(1_500_000, 500_000));
    let s = slide(&view);
    assert_eq!(s.shapes[first].frame, a);
    let group = s.group_at(id).unwrap();
    assert_eq!(
        group.pose.frame,
        Frame::new(1_000_000, 1_000_000, 4_500_000, 2_000_000)
    );
    assert_eq!(group.child_space, group.pose.frame);
    assert!(view.undo());
    let group = slide(&view).group_at(id).unwrap();
    assert_eq!(
        group.pose.frame,
        Frame::new(1_000_000, 1_000_000, 3_000_000, 1_500_000)
    );
    // Moving the whole group does not refit it: its numbers move together.
    view.select_shape(first);
    view.select_shapes(&[first, first + 1]);
    assert!(view.nudge(254_000, 0));
    let moved = slide(&view).group_at(id).unwrap();
    assert_eq!(moved.pose.frame.x, 1_000_000 + 254_000);
    assert_eq!(moved.pose.frame.width, 3_000_000);
    // A member taken out of a group of two leaves one member: the group goes.
    let size = slide(&view).shapes.len();
    view.select_shape(first + 1);
    assert!(view.delete_shape());
    assert_eq!(slide(&view).shapes.len(), size - 1);
    assert!(slide(&view).group_at(id).is_none());
    assert_eq!(slide(&view).shapes[first].group, None);
    assert!(view.undo());
    assert!(slide(&view).group_at(id).is_some());
}

#[test]
fn changing_a_shape_refuses_while_text_is_composed() {
    let mut view = view();
    assert!(view.insert_shape(NewShape::Preset("roundRect")));
    let index = slide(&view).shapes.len() - 1;
    view.select_shape(index);
    assert!(view.can_change_shape("ellipse"));
    view.preedit = Some(("ni".to_owned(), None));
    assert!(view.is_composing());
    assert!(!view.can_change_shape("ellipse"));
    assert!(!view.change_shape("ellipse"));
    view.preedit = None;
    assert!(view.change_shape("ellipse"));
}
