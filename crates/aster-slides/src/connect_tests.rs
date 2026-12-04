use super::*;
use crate::{Frame, Geometry, Object, Pose, Role, Shape, Slide};

fn boxed(x: i64, y: i64, w: i64, h: i64) -> Shape {
    Shape::new(Frame::new(x, y, w, h), Geometry::Rect, Role::Shape)
}

fn connector(name: &str) -> Shape {
    let geometry = Geometry::from_preset(name);
    Shape::new(Frame::new(0, 0, 1_000_000, 500_000), geometry, Role::Shape)
}

/// Two boxes with a connector from the right of the first to the left of
/// the second.
fn deck(kind: &str) -> Slide {
    let mut slide = Slide::default();
    slide
        .shapes
        .push(boxed(1_000_000, 1_000_000, 1_000_000, 500_000));
    slide
        .shapes
        .push(boxed(4_000_000, 3_000_000, 1_000_000, 500_000));
    slide.shapes.push(connector(kind));
    slide.assign_uids();
    assert!(slide.connect(2, START, Some((0, 3))));
    assert!(slide.connect(2, END, Some((1, 1))));
    let before = slide.clone();
    slide.settle_connections(&before, None);
    slide.reroute(2);
    slide
}

fn near(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() <= MIN_EXTENT && (a.1 - b.1).abs() <= MIN_EXTENT
}

fn ends_on_sites(slide: &Slide, connector: usize) {
    let c = &slide.shapes[connector];
    let ends = c.line_ends();
    for end in 0..2 {
        if let Some(conn) = c.connections[end] {
            let target = slide.shape_with_uid(conn.shape).unwrap();
            let site = slide.shapes[target].connection_sites()[conn.site as usize];
            assert!(
                near(ends[end], (site.x, site.y)),
                "end {end}: {:?} against {site:?}",
                ends[end]
            );
        }
    }
}

#[test]
fn rectangles_have_four_sites_top_left_bottom_right() {
    let shape = boxed(100, 200, 1000, 400);
    let sites = shape.connection_sites();
    assert_eq!(sites.len(), 4);
    assert_eq!(
        (sites[0].x, sites[0].y, sites[0].angle),
        (600.0, 200.0, 270.0)
    );
    assert_eq!(
        (sites[1].x, sites[1].y, sites[1].angle),
        (100.0, 400.0, 180.0)
    );
    assert_eq!(
        (sites[2].x, sites[2].y, sites[2].angle),
        (600.0, 600.0, 90.0)
    );
    assert_eq!(
        (sites[3].x, sites[3].y, sites[3].angle),
        (1100.0, 400.0, 0.0)
    );
}

#[test]
fn sites_turn_and_flip_with_the_shape() {
    let mut shape = boxed(0, 0, 1000, 400);
    shape.rotation = 90.0;
    let sites = shape.connection_sites();
    // The top midpoint turned a quarter clockwise is on the right.
    assert!(
        near((sites[0].x, sites[0].y), (700.0, 200.0)),
        "{:?}",
        sites[0]
    );
    assert!((sites[0].angle - 0.0).abs() < 1e-6);
    let mut flipped = boxed(0, 0, 1000, 400);
    flipped.flip_h = true;
    let sites = flipped.connection_sites();
    // The left site is on the right now, and faces right.
    assert_eq!((sites[1].x, sites[1].y), (1000.0, 200.0));
    assert!((sites[1].angle - 0.0).abs() < 1e-6);
    let mut upside = boxed(0, 0, 1000, 400);
    upside.flip_v = true;
    assert_eq!(upside.connection_sites()[0].y, 400.0);
    assert!((upside.connection_sites()[0].angle - 90.0).abs() < 1e-6);
}

#[test]
fn lines_tables_and_inherited_shapes_take_no_connections() {
    let mut line = connector("line");
    assert!(line.can_connect() && !line.takes_connections());
    assert!(line.connection_sites().is_empty());
    let mut inherited = boxed(0, 0, 10, 10);
    inherited.inherited = true;
    assert!(inherited.connection_sites().is_empty());
    line.source = Some(crate::ShapeSource::default());
    // A line read as a `p:sp` cannot hold connections.
    assert!(!line.can_connect());
    line.source = Some(crate::ShapeSource {
        connector: true,
        ..Default::default()
    });
    assert!(line.can_connect());
}

#[test]
fn a_straight_connector_follows_a_moved_shape() {
    let mut slide = deck("straightConnector1");
    ends_on_sites(&slide, 2);
    let before = slide.clone();
    slide.shapes[0].frame.x += 360_000;
    slide.shapes[0].frame.y -= 100_000;
    slide.settle_after_edit(&before, None);
    ends_on_sites(&slide, 2);
    assert_eq!(slide.shapes[2].connections.iter().flatten().count(), 2);
    // Resize, turn and flip follow too.
    for edit in 0..3 {
        let before = slide.clone();
        match edit {
            0 => slide.shapes[1].frame.width += 500_000,
            1 => slide.shapes[1].rotation = 30.0,
            _ => slide.shapes[0].flip_h = true,
        }
        slide.settle_after_edit(&before, None);
        ends_on_sites(&slide, 2);
    }
}

#[test]
fn a_connector_moved_by_itself_is_cut_loose() {
    let mut slide = deck("straightConnector1");
    let before = slide.clone();
    slide.shapes[2].frame.y += 200_000;
    slide.settle_after_edit(&before, None);
    assert_eq!(slide.shapes[2].connections, [None, None]);
    // And it stayed where it was put.
    assert_eq!(slide.shapes[2].frame.y, before.shapes[2].frame.y + 200_000);
}

#[test]
fn moving_the_connector_with_both_its_shapes_keeps_it_glued() {
    let mut slide = deck("bentConnector3");
    let before = slide.clone();
    for shape in &mut slide.shapes {
        shape.frame.x += 500_000;
        shape.frame.y += 250_000;
    }
    slide.settle_after_edit(&before, None);
    assert_eq!(slide.shapes[2].connections.iter().flatten().count(), 2);
    ends_on_sites(&slide, 2);
}

#[test]
fn moving_the_connector_with_one_of_its_shapes_cuts_the_other_end() {
    let mut slide = deck("straightConnector1");
    let before = slide.clone();
    slide.shapes[0].frame.x += 500_000;
    slide.shapes[2].frame.x += 500_000;
    slide.shapes[2].frame.width -= 0;
    slide.settle_after_edit(&before, None);
    let c = &slide.shapes[2];
    assert!(c.connections[START].is_some());
    assert!(c.connections[END].is_none());
}

#[test]
fn deleting_a_shape_cuts_the_connections_to_it() {
    let mut slide = deck("straightConnector1");
    let before = slide.clone();
    slide.shapes.remove(1);
    slide.settle_after_edit(&before, None);
    let c = &slide.shapes[1];
    assert!(c.connections[START].is_some());
    assert!(c.connections[END].is_none());
    // The connector stayed where it was.
    assert_eq!(c.frame, before.shapes[2].frame);
}

#[test]
fn a_connection_to_a_site_a_shape_lost_goes() {
    let mut slide = deck("straightConnector1");
    let before = slide.clone();
    slide.shapes[1].geometry = Geometry::Other("triangle".to_owned());
    // The triangle has six sites; site 1 is still there.
    slide.settle_after_edit(&before, None);
    assert!(slide.shapes[2].connections[END].is_some());
    ends_on_sites(&slide, 2);
    let before = slide.clone();
    slide.shapes[1].geometry = Geometry::Rect;
    slide.shapes[2].connections[END] = Some(Connection { shape: 1, site: 9 });
    slide.shapes[2].connections[END] = Some(Connection {
        shape: slide.shapes[1].uid,
        site: 9,
    });
    slide.settle_after_edit(&before, None);
    assert!(slide.shapes[2].connections[END].is_none());
}

#[test]
fn copies_keep_connections_between_themselves_only() {
    let mut slide = deck("bentConnector3");
    let uid = |s: &Slide, i: usize| s.shapes[i].uid;
    // The three together.
    let first = slide.shapes.len();
    let copies: Vec<Shape> = slide.shapes.clone();
    slide.shapes.extend(copies);
    slide.renumber_copies(first);
    let c = &slide.shapes[first + 2];
    assert_eq!(
        c.connections,
        [
            Some(Connection {
                shape: uid(&slide, first),
                site: 3
            }),
            Some(Connection {
                shape: uid(&slide, first + 1),
                site: 1
            })
        ]
    );
    // The originals are as they were.
    assert_eq!(
        slide.shapes[2].connections[0].unwrap().shape,
        uid(&slide, 0)
    );
    // The connector alone.
    let first = slide.shapes.len();
    let alone = slide.shapes[2].clone();
    slide.shapes.push(alone);
    slide.renumber_copies(first);
    assert_eq!(slide.shapes[first].connections, [None, None]);
    // Unique ids all over.
    let mut ids: Vec<u32> = slide.shapes.iter().map(|s| s.uid).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), slide.shapes.len());
}

#[test]
fn an_unglued_end_stays_and_a_glued_one_follows() {
    let mut slide = deck("straightConnector1");
    slide.shapes[2].connections[END] = None;
    let end_before = slide.shapes[2].line_ends()[END];
    let before = slide.clone();
    slide.shapes[0].frame.y += 700_000;
    slide.settle_after_edit(&before, None);
    let c = &slide.shapes[2];
    assert!(near(c.line_ends()[END], end_before));
    ends_on_sites(&slide, 2);
}

#[test]
fn nearest_site_and_sites_near() {
    let slide = deck("straightConnector1");
    let site = slide.shapes[1].connection_sites()[1];
    let found = slide
        .nearest_site(site.x + 30_000.0, site.y - 20_000.0, 100_000.0, Some(2))
        .unwrap();
    assert_eq!((found.0, found.1), (1, 1));
    assert!(
        slide
            .nearest_site(site.x + 400_000.0, site.y + 100_000.0, 100_000.0, Some(2))
            .is_none()
    );
    let near = slide.sites_near(site.x - 50_000.0, site.y, 100_000.0, Some(2));
    assert_eq!(near.len(), 1);
    assert_eq!(near[0].1.len(), 4);
    // The connector itself shows none.
    assert!(
        slide
            .sites_near(0.0, 0.0, 10.0, Some(2))
            .iter()
            .all(|(i, _)| *i != 2)
    );
}

fn placed(route: &Route, curved: bool) -> Shape {
    let mut shape = connector("bentConnector3");
    apply_route(&mut shape, route, curved);
    shape
}

#[test]
fn every_pair_of_directions_gets_a_route_that_leaves_and_enters_right() {
    let faces = [0.0, 90.0, 180.0, 270.0];
    let spots = [
        (1_000_000.0, 1_000_000.0),
        (3_000_000.0, 1_000_000.0),
        (-1_000_000.0, 1_000_000.0),
        (1_000_000.0, 3_000_000.0),
        (1_000_000.0, -1_000_000.0),
        (3_000_000.0, 3_000_000.0),
        (-2_000_000.0, -2_000_000.0),
        (1_000_000.0, 0.0),
        (0.0, 1_000_000.0),
        (0.0, 0.0),
    ];
    for &fa in &faces {
        for &fb in &faces {
            for &(dx, dy) in &spots {
                let from = ((5_000_000.0, 5_000_000.0), step_of(fa));
                let to = ((5_000_000.0 + dx, 5_000_000.0 + dy), step_of(fb));
                let route = route(from, to).unwrap_or_else(|| panic!("{fa} {fb} {dx} {dy}"));
                let shape = placed(&route, false);
                let points = path_points(&shape);
                assert!(near(points[0], from.0), "{fa} {fb} {dx} {dy}: {points:?}");
                assert!(
                    near(*points.last().unwrap(), to.0),
                    "{fa} {fb} {dx} {dy}: {points:?}"
                );
                assert!(
                    fits(&points, from.1, to.1).is_some(),
                    "{fa} {fb} {dx} {dy}: {points:?} {route:?}"
                );
            }
        }
    }
}

#[test]
fn facing_sites_get_the_z_shape_and_a_corner_gets_the_l_shape() {
    // Right site to a left site down and to the right: three segments.
    let z = route(
        ((0.0, 0.0), (1.0, 0.0)),
        ((2_000_000.0, 1_000_000.0), (-1.0, 0.0)),
    )
    .unwrap();
    assert_eq!(z.segments, 3);
    assert_eq!(z.adjust[0], 0.5);
    // Right site to a top site down and to the right: two.
    let l = route(
        ((0.0, 0.0), (1.0, 0.0)),
        ((2_000_000.0, 1_000_000.0), (0.0, -1.0)),
    )
    .unwrap();
    assert_eq!(l.segments, 2);
    // Two right sites: round to the far side, three segments, an adjust
    // beyond the frame.
    let u = route(
        ((0.0, 0.0), (1.0, 0.0)),
        ((2_000_000.0, 1_000_000.0), (1.0, 0.0)),
    )
    .unwrap();
    assert_eq!(u.segments, 3);
    assert!(u.adjust[0] > 1.0);
    // The target behind the start: more segments.
    let back = route(
        ((0.0, 0.0), (1.0, 0.0)),
        ((-2_000_000.0, 1_000_000.0), (-1.0, 0.0)),
    )
    .unwrap();
    assert!(back.segments >= 4);
}

#[test]
fn a_connector_between_aligned_shapes_has_a_frame_a_point_wide() {
    let route = route(((0.0, 0.0), (1.0, 0.0)), ((2_000_000.0, 0.0), (-1.0, 0.0))).unwrap();
    assert_eq!(route.segments, 3);
    assert_eq!(route.frame.height, MIN_EXTENT as i64);
    // And two right sites on a line loop out by an adjust far beyond one.
    let loops = route_loop();
    assert!(loops.adjust[0].abs() > 1.0 || loops.adjust[1].abs() > 1.0);
}

fn route_loop() -> Route {
    route(((0.0, 0.0), (1.0, 0.0)), ((0.0, 2_000_000.0), (1.0, 0.0))).unwrap()
}

#[test]
fn elbow_connectors_are_routed_when_their_shapes_move() {
    let mut slide = deck("bentConnector3");
    ends_on_sites(&slide, 2);
    for (dx, dy) in [
        (0, 2_500_000),
        (-4_000_000, 0),
        (0, -2_800_000),
        (-2_000_000, 1_500_000),
    ] {
        let before = slide.clone();
        slide.shapes[1].frame.x += dx;
        slide.shapes[1].frame.y += dy;
        slide.settle_after_edit(&before, None);
        ends_on_sites(&slide, 2);
        let points = path_points(&slide.shapes[2]);
        let a = slide.shapes[0].connection_sites()[3];
        let b = slide.shapes[1].connection_sites()[1];
        assert!(
            fits(&points, step_of(a.angle), step_of(b.angle)).is_some(),
            "{dx} {dy}: {points:?}"
        );
    }
}

#[test]
fn curved_connectors_keep_the_curved_family() {
    let mut slide = deck("curvedConnector3");
    let before = slide.clone();
    slide.shapes[1].frame.y += 1_000_000;
    slide.settle_after_edit(&before, None);
    let name = slide.shapes[2].geometry.preset_name().unwrap().to_owned();
    assert!(name.starts_with("curvedConnector"), "{name}");
    ends_on_sites(&slide, 2);
}

#[test]
fn nothing_changes_when_nothing_moved() {
    let slide = deck("bentConnector3");
    let mut again = slide.clone();
    let changed = again.settle_after_edit(&slide, None);
    assert!(!changed);
    assert_eq!(again, slide);
}

#[test]
fn changing_a_shape_keeps_everything_but_its_geometry() {
    let mut slide = Slide::default();
    let mut a = boxed(0, 0, 1000, 500);
    a.adjust = vec![("adj".to_owned(), 1000.0)];
    a.geometry = Geometry::RoundRect;
    a.fill = Some(crate::Fill::Solid([1, 2, 3, 255]));
    a.rotation = 20.0;
    slide.shapes.push(a.clone());
    let mut picture = boxed(0, 0, 100, 100);
    picture.role = Role::Picture;
    slide.shapes.push(picture);
    let mut table = boxed(0, 0, 100, 100);
    table.role = Role::Table;
    slide.shapes.push(table);
    slide.shapes.push(connector("line"));
    assert_eq!(slide.change_shape(&[0, 1, 2, 3], "star5"), 2);
    let b = &slide.shapes[0];
    assert_eq!(b.geometry, Geometry::Other("star5".to_owned()));
    assert!(b.adjust.is_empty());
    assert_eq!(
        (b.frame, b.fill.clone(), b.rotation),
        (a.frame, a.fill, 20.0)
    );
    assert_eq!(
        slide.shapes[1].geometry,
        Geometry::Other("star5".to_owned())
    );
    assert_eq!(slide.shapes[2].geometry, Geometry::Rect);
    // A line becomes a connector, never an area.
    assert_eq!(slide.change_shape(&[3], "rect"), 0);
    assert_eq!(slide.change_shape(&[3], "bentConnector3"), 1);
    assert_eq!(slide.change_shape(&[0], "bentConnector3"), 0);
    assert_eq!(slide.change_shape(&[0], "noSuchPreset"), 0);
    assert!(!slide.shapes[0].can_change_shape("line"));
    // Back to a plain rectangle.
    assert_eq!(slide.change_shape(&[0], "rect"), 1);
    assert_eq!(slide.shapes[0].geometry, Geometry::Rect);
}

#[test]
fn a_group_keeps_its_connections() {
    let mut slide = deck("straightConnector1");
    let id = slide
        .group_objects(&[Object::Shape(0), Object::Shape(1)])
        .unwrap();
    assert!(slide.group_at(id).is_some());
    let c = slide.shapes.iter().position(|s| s.can_connect()).unwrap();
    assert_eq!(slide.shapes[c].connections.iter().flatten().count(), 2);
    // The group moves; the connector (not in it) is cut at neither end:
    // its shapes moved, it did not.
    let before = slide.clone();
    slide.transform_group(
        id,
        Pose::new(Frame::new(
            slide.group_at(id).unwrap().pose.frame.x + 300_000,
            slide.group_at(id).unwrap().pose.frame.y,
            slide.group_at(id).unwrap().pose.frame.width,
            slide.group_at(id).unwrap().pose.frame.height,
        )),
    );
    slide.settle_after_edit(&before, None);
    let c = slide.shapes.iter().position(|s| s.can_connect()).unwrap();
    ends_on_sites(&slide, c);
    assert_eq!(slide.shapes[c].connections.iter().flatten().count(), 2);
}
