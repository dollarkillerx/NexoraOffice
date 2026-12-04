//! Every preset outline, at several sizes and with extreme adjust values:
//! the path is finite and inside a sane box, and nothing panics.

use aster_shapes::{Cmd, SubPath, is_connector, is_preset, preset, preset_names, text_insets};

fn points(paths: &[SubPath]) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    for cmd in paths.iter().flat_map(|p| &p.cmds) {
        match *cmd {
            Cmd::Move(p) | Cmd::Line(p) => out.push(p),
            Cmd::Quad(a, p) => out.extend([a, p]),
            Cmd::Cubic(a, b, p) => out.extend([a, b, p]),
            Cmd::Close => {}
        }
    }
    out
}

/// Callouts reach out of their frame by design.
fn may_leave_frame(name: &str) -> bool {
    name.to_lowercase().contains("callout") || is_connector(name)
}

#[test]
fn every_name_is_a_preset_and_has_an_outline() {
    let names = preset_names();
    assert!(names.len() >= 140, "{}", names.len());
    let mut seen = std::collections::HashSet::new();
    for name in &names {
        assert!(seen.insert(*name), "{name} is listed twice");
        assert!(is_preset(name), "{name}");
        let paths = preset(name, &[], 120.0, 60.0).unwrap_or_else(|| panic!("{name}"));
        assert!(!paths.is_empty(), "{name}");
        assert!(points(&paths).len() >= 2, "{name}");
    }
    assert!(preset("noSuchPreset", &[], 10.0, 10.0).is_none());
    assert!(!is_preset("noSuchPreset"));
}

#[test]
fn shapes_stay_in_their_frame() {
    for name in preset_names() {
        for (w, h) in [(120.0, 60.0), (60.0, 120.0), (90.0, 90.0), (1000.0, 10.0)] {
            let paths = preset(name, &[], w, h).unwrap();
            // Control points of curves lie a little outside the curve.
            let (sx, sy) = if may_leave_frame(name) {
                (2.0 * w.max(h), 2.0 * w.max(h))
            } else {
                (0.15 * w + 0.5, 0.15 * h + 0.5)
            };
            for (x, y) in points(&paths) {
                assert!(
                    x > -sx && y > -sy && x < w + sx && y < h + sy,
                    "{name} {w}x{h}: {x} {y}"
                );
            }
        }
    }
}

#[test]
fn extreme_sizes_and_adjust_values_give_finite_paths() {
    let adjust_names = [
        "adj", "adj1", "adj2", "adj3", "adj4", "adj5", "adj6", "adj7", "adj8",
    ];
    let values = [f64::NAN, -1e12, -100_000.0, -1.0, 0.0, 1.0, 100_000.0, 1e12];
    let sizes = [
        (120.0, 60.0),
        (60.0, 120.0),
        (0.0, 0.0),
        (0.0, 50.0),
        (50.0, 0.0),
        (1e-6, 1e-6),
        (1.0, 1.0),
        (1e12, 1e12),
        (f64::NAN, 10.0),
        (-5.0, 10.0),
    ];
    for name in preset_names() {
        for &(w, h) in &sizes {
            for value in values {
                let adjust: Vec<(String, f64)> = adjust_names
                    .iter()
                    .map(|n| ((*n).to_owned(), value))
                    .collect();
                let paths = preset(name, &adjust, w, h).unwrap_or_else(|| panic!("{name}"));
                let (cw, ch) = (
                    if w.is_finite() { w.max(0.0) } else { 0.0 },
                    if h.is_finite() { h.max(0.0) } else { 0.0 },
                );
                let all = points(&paths);
                assert!(all.len() < 5_000, "{name} has {} points", all.len());
                // A connector loops out by many times its frame.
                let reach = if aster_shapes::is_connector(name) {
                    1e4
                } else {
                    1.0
                };
                for (x, y) in all {
                    assert!(x.is_finite() && y.is_finite(), "{name} {w}x{h} {value}");
                    assert!(
                        x >= -cw * reach - 1.0
                            && x <= 2.0 * cw * reach + 1.0
                            && y >= -ch * reach - 1.0
                            && y <= 2.0 * ch * reach + 1.0,
                        "{name} {w}x{h} adj {value}: {x} {y}"
                    );
                }
                if let Some(insets) = text_insets(name, &adjust, w, h) {
                    assert!(insets.iter().all(|v| v.is_finite() && *v >= 0.0), "{name}");
                }
            }
        }
    }
}

#[test]
fn adjust_values_change_the_new_outlines() {
    let cases = [
        ("star8", "adj", 10_000.0),
        ("wedgeRectCallout", "adj1", 40_000.0),
        ("chevron", "adj", 10_000.0),
        ("can", "adj", 40_000.0),
        ("blockArc", "adj3", 10_000.0),
        ("bentConnector3", "adj1", 20_000.0),
        ("curvedConnector3", "adj1", 80_000.0),
        ("round2SameRect", "adj1", 40_000.0),
        ("mathPlus", "adj1", 10_000.0),
        ("leftBrace", "adj2", 20_000.0),
    ];
    for (name, key, value) in cases {
        let default = preset(name, &[], 100.0, 80.0).unwrap();
        let changed = preset(name, &[(key.to_owned(), value)], 100.0, 80.0).unwrap();
        assert_ne!(default, changed, "{name} {key}");
    }
}

#[test]
fn lines_are_not_filled_and_areas_are() {
    for name in preset_names() {
        let paths = preset(name, &[], 100.0, 50.0).unwrap();
        let filled = paths.iter().any(|p| p.fill);
        assert_eq!(filled, !is_connector(name), "{name}");
    }
}

#[test]
fn text_rectangles_are_inside_the_frame() {
    for name in preset_names() {
        if let Some([l, t, r, b]) = text_insets(name, &[], 100.0, 50.0) {
            assert!(l + r <= 100.5 && t + b <= 50.5, "{name}: {l} {t} {r} {b}");
        }
    }
    assert!(text_insets("star8", &[], 100.0, 100.0).is_some());
    assert!(text_insets("flowChartDelay", &[], 100.0, 100.0).is_some());
}
