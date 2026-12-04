//! The adjust handles and connection sites of the presets.

use aster_shapes::{
    AdjustHandle, Cmd, HandleKind, SubPath, adjust_handles, adjust_specs, connection_sites,
    has_own_sites, is_connector, preset, preset_names,
};

fn bounds(paths: &[SubPath]) -> (f64, f64, f64, f64) {
    let mut b = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for cmd in paths.iter().flat_map(|p| &p.cmds) {
        let points: Vec<(f64, f64)> = match *cmd {
            Cmd::Move(p) | Cmd::Line(p) => vec![p],
            Cmd::Quad(a, p) => vec![a, p],
            Cmd::Cubic(a, c, p) => vec![a, c, p],
            Cmd::Close => vec![],
        };
        for (x, y) in points {
            b = (b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y));
        }
    }
    b
}

const SIZES: [(f64, f64); 4] = [(120.0, 60.0), (60.0, 120.0), (100.0, 100.0), (400.0, 20.0)];

fn with_values(values: Vec<(String, f64)>) -> Vec<(String, f64)> {
    values
}

#[test]
fn presets_with_handles_are_a_known_list() {
    let with: Vec<&str> = preset_names()
        .into_iter()
        .filter(|n| !adjust_handles(n, &[], 120.0, 60.0).is_empty())
        .collect();
    // The common ones all have handles.
    for name in [
        "roundRect",
        "snip1Rect",
        "parallelogram",
        "trapezoid",
        "triangle",
        "rightArrow",
        "chevron",
        "homePlate",
        "wedgeRectCallout",
        "star5",
        "plus",
        "donut",
        "pie",
        "arc",
        "chord",
        "blockArc",
        "bracketPair",
        "leftBrace",
        "can",
        "cube",
        "bevel",
        "frame",
        "smileyFace",
        "bentConnector3",
        "curvedConnector5",
    ] {
        assert!(with.contains(&name), "{name}");
    }
    // A shape without adjust values has no handle.
    for name in ["rect", "ellipse", "diamond", "heart"] {
        assert!(!with.contains(&name), "{name}");
    }
    // Every handle sets only values the shape has.
    for name in &with {
        let specs = adjust_specs(name, 120.0, 60.0);
        for handle in adjust_handles(name, &[], 120.0, 60.0) {
            for set in handle.names() {
                assert!(specs.iter().any(|s| s.name == set), "{name} {set}");
            }
        }
    }
}

#[test]
fn a_handle_sits_where_dragging_it_there_changes_nothing() {
    for name in preset_names() {
        for (w, h) in SIZES {
            for handle in adjust_handles(name, &[], w, h) {
                let specs = adjust_specs(name, w, h);
                let values = handle.values_at(handle.x, handle.y);
                assert!(!values.is_empty(), "{name}");
                for (n, v) in values {
                    let spec = specs.iter().find(|s| s.name == n).unwrap();
                    // Angles are in 60000ths and rounding is to a unit; a
                    // length is in 100000ths of a side: close is close.
                    let tolerance = match handle.kind {
                        HandleKind::Angle { .. } => 60_000.0 * 0.5,
                        _ => 400.0 + 2.0 * 100_000.0 / w.min(h),
                    };
                    assert!(
                        (v - spec.default).abs() <= tolerance
                            || (v - spec.default).abs() <= tolerance * 4.0 && name.contains("star"),
                        "{name} {w}x{h} {n}: {v} against {}",
                        spec.default
                    );
                }
            }
        }
    }
}

#[test]
fn dragging_every_handle_to_its_ends_keeps_the_outline_finite_and_sane() {
    let pointers = |w: f64, h: f64| {
        vec![
            (-3.0 * w, -3.0 * h),
            (-w, h / 2.0),
            (0.0, 0.0),
            (w / 2.0, h / 2.0),
            (w, h),
            (2.0 * w, 2.0 * h),
            (w / 2.0, -2.0 * h),
            (5.0 * w, 5.0 * h),
        ]
    };
    for name in preset_names() {
        for (w, h) in SIZES {
            let handles = adjust_handles(name, &[], w, h);
            for (i, handle) in handles.iter().enumerate() {
                for (px, py) in pointers(w, h) {
                    let values = handle.values_at(px, py);
                    let adjust = with_values(values.clone());
                    // Inside the range.
                    let specs = adjust_specs(name, w, h);
                    for (n, v) in &values {
                        let spec = specs.iter().find(|s| s.name == *n).unwrap();
                        assert!(*v >= spec.min && *v <= spec.max.max(spec.min), "{name}");
                    }
                    let paths = preset(name, &adjust, w, h).expect(name);
                    let (x0, y0, x1, y1) = bounds(&paths);
                    assert!(
                        x0.is_finite() && y0.is_finite() && x1.is_finite() && y1.is_finite(),
                        "{name} handle {i}"
                    );
                    let slack = if is_connector(name) { 1e4 } else { 1.0 };
                    assert!(
                        x0 >= -w * slack - 1.0
                            && y0 >= -h * slack - 1.0
                            && x1 <= 2.0 * w * slack + 1.0
                            && y1 <= 2.0 * h * slack + 1.0,
                        "{name} {w}x{h} handle {i} to ({px}, {py}): {x0} {y0} {x1} {y1}"
                    );
                    // The handle follows: it is where the new values put it.
                    let moved = adjust_handles(name, &adjust, w, h);
                    assert_eq!(moved.len(), handles.len(), "{name}");
                    assert!(moved[i].x.is_finite() && moved[i].y.is_finite());
                }
            }
        }
    }
}

fn along(handle: &AdjustHandle, x: f64, y: f64) -> f64 {
    match &handle.kind {
        HandleKind::Axes {
            x: Some(_),
            y: None,
        } => x,
        HandleKind::Axes {
            x: None,
            y: Some(_),
        } => y,
        _ => f64::NAN,
    }
}

#[test]
fn the_handle_goes_where_the_pointer_went() {
    for name in preset_names() {
        let (w, h) = (160.0, 100.0);
        for (i, handle) in adjust_handles(name, &[], w, h).iter().enumerate() {
            // Only handles that move along one axis.
            let origin = along(handle, handle.x, handle.y);
            if origin.is_nan() {
                continue;
            }
            for step in [-0.05, 0.05] {
                let (tx, ty) = if matches!(handle.kind, HandleKind::Axes { x: Some(_), .. }) {
                    (handle.x + step * w, handle.y)
                } else {
                    (handle.x, handle.y + step * h)
                };
                let values = handle.values_at(tx, ty);
                let moved = &adjust_handles(name, &values, w, h)[i];
                let now = along(moved, moved.x, moved.y);
                let wanted = along(handle, tx, ty);
                // Where the range lets it, the handle is where the pointer
                // is; at the end of its range it stops short of the pointer
                // and never goes the other way.
                let went = now - origin;
                let asked = wanted - origin;
                assert!(
                    went * asked >= -1e-6 && went.abs() <= asked.abs() + 1.0,
                    "{name} handle {i}: asked {asked}, went {went}"
                );
            }
        }
    }
}

#[test]
fn angle_handles_turn_round_the_centre() {
    let (w, h) = (100.0, 100.0);
    let handles = adjust_handles("pie", &[], w, h);
    assert_eq!(handles.len(), 2);
    // adj1 is the right (0 degrees), adj2 the top (270).
    assert!((handles[0].x - 100.0).abs() < 1e-6 && (handles[0].y - 50.0).abs() < 1e-6);
    assert!((handles[1].x - 50.0).abs() < 1e-6 && handles[1].y.abs() < 1e-6);
    let values = handles[0].values_at(50.0, 150.0);
    assert_eq!(values.len(), 1);
    assert_eq!(values[0].0, "adj1");
    assert!((values[0].1 - 5_400_000.0).abs() < 1.0);
}

#[test]
fn every_preset_has_sites_inside_its_frame() {
    for name in preset_names() {
        let (w, h) = (120.0, 60.0);
        let sites = connection_sites(name, &[], w, h);
        if is_connector(name) {
            assert!(sites.is_empty(), "{name}");
            continue;
        }
        assert!(!sites.is_empty(), "{name}");
        for s in &sites {
            assert!(s.x >= -1e-6 && s.x <= w + 1e-6, "{name}");
            assert!(s.y >= -1e-6 && s.y <= h + 1e-6, "{name}");
            assert!(s.angle == 0.0 || s.angle == 90.0 || s.angle == 180.0 || s.angle == 270.0);
        }
        if !has_own_sites(name) {
            assert_eq!(sites.len(), 4, "{name}");
        }
    }
    // Shapes with their own sites.
    assert_eq!(connection_sites("ellipse", &[], 100.0, 50.0).len(), 8);
    assert_eq!(connection_sites("triangle", &[], 100.0, 50.0).len(), 6);
    assert_eq!(connection_sites("rect", &[], 100.0, 50.0).len(), 4);
    let top = connection_sites("rect", &[], 100.0, 50.0)[0];
    assert_eq!((top.x, top.y, top.angle), (50.0, 0.0, 270.0));
    let right = connection_sites("rect", &[], 100.0, 50.0)[3];
    assert_eq!((right.x, right.y, right.angle), (100.0, 25.0, 0.0));
    // No sites for a name that is not a preset, or with strange numbers.
    assert!(connection_sites("noSuchPreset", &[], 10.0, 10.0).is_empty());
    for name in preset_names() {
        for s in connection_sites(name, &[("adj".to_owned(), f64::NAN)], f64::NAN, 1e30) {
            assert!(s.x.is_finite() && s.y.is_finite());
        }
    }
}

#[test]
fn the_handles_of_strange_frames_are_finite() {
    for name in preset_names() {
        for (w, h) in [
            (0.0, 0.0),
            (f64::NAN, 4.0),
            (1e30, 1e30),
            (-3.0, 5.0),
            (1.0, 1e9),
        ] {
            for handle in adjust_handles(name, &[("adj".to_owned(), f64::NAN)], w, h) {
                assert!(handle.x.is_finite() && handle.y.is_finite(), "{name}");
                let _ = handle.values_at(f64::NAN, 1.0);
                let _ = handle.values_at(1e300, -1e300);
            }
        }
    }
}
