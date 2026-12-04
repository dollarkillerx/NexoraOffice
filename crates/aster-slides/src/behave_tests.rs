use super::*;

fn vars() -> Vars {
    Vars {
        x: 0.5,
        y: 0.25,
        w: 0.2,
        h: 0.1,
        progress: 0.5,
    }
}

fn eval(text: &str) -> Option<f64> {
    Expr::parse(text)?.eval(&vars())
}

fn close(a: Option<f64>, b: f64) -> bool {
    a.is_some_and(|a| (a - b).abs() < 1e-9)
}

#[test]
fn formulas_of_powerpoints_own_presets_evaluate() {
    let table: &[(&str, f64)] = &[
        ("0.5", 0.5),
        ("(0.5)", 0.5),
        (".5", 0.5),
        ("1E-1", 0.1),
        ("#ppt_x", 0.5),
        ("ppt_x", 0.5),
        ("(ppt_y)", 0.25),
        ("#ppt_y+0.4", 0.65),
        ("#ppt_y+1", 1.25),
        ("#ppt_y-.03", 0.22),
        ("1+#ppt_h/2", 1.05),
        ("0-#ppt_w/2", -0.1),
        ("-#ppt_w/2", -0.1),
        ("2/3*#ppt_w", 2.0 / 3.0 * 0.2),
        ("#ppt_h/3+#ppt_w*0.1", 0.1 / 3.0 + 0.02),
        (
            "#ppt_w*sin(2.5*pi*$)",
            0.2 * (2.5 * std::f64::consts::PI * 0.5).sin(),
        ),
        ("(#ppt_x+#ppt_w)*2", 1.4),
        ("2^3", 8.0),
        ("-2^2", -4.0),
        ("max(1, #ppt_x)", 1.0),
        ("min(1,#ppt_x)", 0.5),
        ("abs(0-3)", 3.0),
        ("sqrt(4)", 2.0),
        ("cos(0)", 1.0),
        ("  1 +  2 ", 3.0),
        ("$", 0.5),
        ("--1", 1.0),
    ];
    for (text, want) in table {
        assert!(
            close(eval(text), *want),
            "{text}: {:?} vs {want}",
            eval(text)
        );
    }
}

#[test]
fn wrong_formulas_are_inert_and_never_panic() {
    for text in [
        "",
        "   ",
        "1+",
        "(1",
        "1)",
        "foo",
        "#nothing",
        "sin",
        "sin(",
        "sin(1,2)",
        "min(1)",
        "1 2",
        "1..2.3",
        "$$",
        "1/0",
        "sqrt(0-1)",
        "ln(0)",
        "é",
        "1e999",
        "#",
        "ppt_x(",
    ] {
        assert_eq!(eval(text), None, "{text:?}");
    }
    // Too long and too deep.
    let long = "1+".repeat(MAX_EXPR_LEN) + "1";
    assert!(Expr::parse(&long).is_none());
    let deep = "(".repeat(100) + "1" + &")".repeat(100);
    assert!(Expr::parse(&deep).is_none());
    let neg = "-".repeat(200) + "1";
    assert!(Expr::parse(&neg).is_none());
    let nested = "sin(".repeat(60) + "1" + &")".repeat(60);
    assert!(Expr::parse(&nested).is_none());
}

#[test]
fn time_runs_holds_repeats_and_reverses() {
    let timing = Timing {
        delay_ms: 100,
        duration_ms: 1000,
        ..Default::default()
    };
    assert_eq!(timing.progress_at(50.0), None);
    assert_eq!(timing.progress_at(100.0), Some(0.0));
    assert_eq!(timing.progress_at(600.0), Some(0.5));
    assert_eq!(timing.progress_at(1100.0), Some(1.0));
    assert_eq!(timing.progress_at(1e9), Some(1.0));
    assert_eq!(timing.progress_at(f64::INFINITY), Some(1.0));
    assert!(timing.is_running(600.0));
    assert!(!timing.is_running(1200.0));
    assert!(!timing.is_running(50.0));
    assert_eq!(timing.end_ms(), 1100);

    // It does not hold: gone when over.
    let removed = Timing {
        hold: false,
        ..timing
    };
    assert_eq!(removed.progress_at(600.0), Some(0.5));
    assert_eq!(removed.progress_at(1200.0), None);

    // There and back.
    let rev = Timing {
        auto_rev: true,
        delay_ms: 0,
        ..timing
    };
    assert_eq!(rev.progress_at(500.0), Some(0.5));
    assert_eq!(rev.progress_at(1000.0), Some(1.0));
    assert_eq!(rev.progress_at(1500.0), Some(0.5));
    // Over: it is back where it began.
    assert_eq!(rev.progress_at(2500.0), Some(0.0));
    assert_eq!(rev.end_ms(), 2000);

    // Three times.
    let thrice = Timing {
        repeat: Repeat::Times(3.0),
        delay_ms: 0,
        ..timing
    };
    assert_eq!(thrice.progress_at(1500.0), Some(0.5));
    assert_eq!(thrice.progress_at(2250.0), Some(0.25));
    assert_eq!(thrice.progress_at(9999.0), Some(1.0));
    assert_eq!(thrice.end_ms(), 3000);

    // Without end: always in the middle of something, and one run counts
    // for the end of its step.
    let endless = Timing {
        repeat: Repeat::Indefinite,
        delay_ms: 0,
        ..timing
    };
    assert!(endless.is_endless());
    assert_eq!(endless.progress_at(1500.0), Some(0.5));
    assert_eq!(endless.progress_at(1e12), Some(0.0));
    assert!(endless.is_running(1e12));
    assert_eq!(endless.end_ms(), 1000);
    assert!(endless.progress_at(f64::INFINITY).is_some());
}

#[test]
fn repeat_counts_are_read_bounded() {
    assert_eq!(Repeat::from_attr(None), Repeat::Times(1.0));
    assert_eq!(Repeat::from_attr(Some("3000")), Repeat::Times(3.0));
    assert_eq!(Repeat::from_attr(Some("indefinite")), Repeat::Indefinite);
    assert_eq!(Repeat::from_attr(Some("nonsense")), Repeat::Times(1.0));
    assert_eq!(
        Repeat::from_attr(Some("99999999999")),
        Repeat::Times(MAX_REPEATS)
    );
    assert_eq!(Repeat::from_attr(Some("-5")), Repeat::Times(1.0));
}

#[test]
fn speeding_up_and_slowing_down_arrive_together() {
    for (a, d) in [
        (0.0, 0.0),
        (0.5, 0.0),
        (0.0, 0.5),
        (0.5, 0.5),
        (1.0, 0.0),
        (0.2, 0.3),
    ] {
        assert!(shape(0.0, a, d).abs() < 1e-6);
        assert!((shape(1.0, a, d) - 1.0).abs() < 1e-6, "{a} {d}");
        let mut last = -1.0;
        for i in 0..=20 {
            let v = shape(i as f32 / 20.0, a, d);
            assert!(v >= last - 1e-6, "monotone {a} {d} {i}");
            last = v;
        }
    }
    // Speeding up starts slower than a steady run, slowing down faster.
    assert!(shape(0.25, 0.5, 0.0) < 0.25);
    assert!(shape(0.25, 0.0, 0.5) > 0.25);
}

#[test]
fn filters_are_read_by_name_and_word() {
    assert_eq!(Filter::parse("fade"), Filter::Fade);
    assert_eq!(Filter::parse("wipe(down)"), Filter::Wipe(Side::Bottom));
    assert_eq!(Filter::parse("wipe(up)"), Filter::Wipe(Side::Top));
    assert_eq!(Filter::parse("wipe(left)"), Filter::Wipe(Side::Left));
    assert_eq!(Filter::parse("wipe(right)"), Filter::Wipe(Side::Right));
    assert_eq!(
        Filter::parse("blinds(vertical)"),
        Filter::Blinds(Orient::Vertical)
    );
    assert_eq!(
        Filter::parse("blinds(horizontal)"),
        Filter::Blinds(Orient::Horizontal)
    );
    assert_eq!(Filter::parse("box(in)"), Filter::Box(true));
    assert_eq!(Filter::parse("box(out)"), Filter::Box(false));
    assert_eq!(
        Filter::parse("checkerboard(down)"),
        Filter::Checkerboard(Orient::Vertical)
    );
    assert_eq!(Filter::parse("circle(out)"), Filter::Circle(false));
    assert_eq!(Filter::parse("diamond(in)"), Filter::Diamond(true));
    assert_eq!(Filter::parse("dissolve"), Filter::Dissolve);
    assert_eq!(Filter::parse("plus(out)"), Filter::Plus(false));
    assert_eq!(
        Filter::parse("randombar(vertical)"),
        Filter::RandomBar(Orient::Vertical)
    );
    assert_eq!(Filter::parse("slide(fromTop)"), Filter::Slide(Side::Top));
    assert_eq!(Filter::parse("slide(fromLeft)"), Filter::Slide(Side::Left));
    assert_eq!(
        Filter::parse("strips(downLeft)"),
        Filter::Strips(Corner::LeftDown)
    );
    assert_eq!(Filter::parse("wedge"), Filter::Wedge);
    assert_eq!(Filter::parse("wheel(4)"), Filter::Wheel(4));
    assert_eq!(Filter::parse("wheel(999)"), Filter::Wheel(1));
    assert_eq!(
        Filter::parse("barn(inVertical)"),
        Filter::Barn(Orient::Vertical, true)
    );
    assert_eq!(
        Filter::parse("barn(outHorizontal)"),
        Filter::Barn(Orient::Horizontal, false)
    );
    assert_eq!(Filter::parse("image"), Filter::Fade);
    assert_eq!(Filter::parse("something new"), Filter::Other);
    assert_eq!(Filter::parse(""), Filter::Other);
}

#[test]
fn motion_paths_read_absolute_and_relative_points() {
    let path = parse_path("M 0 0 L 0.1 0.2 C 0.2 0.2 0.3 0.3 0.4 0.4 E");
    assert_eq!(path.len(), 3);
    assert_eq!(path[1], PathCmd::Line((0.1, 0.2)));
    assert_eq!(path[2], PathCmd::Cubic((0.2, 0.2), (0.3, 0.3), (0.4, 0.4)));

    let rel = parse_path("M 0.1 0.1 l 0.1 0.2 l 0.1 0.1 Z");
    assert_eq!(rel[1], PathCmd::Line((0.2, 0.30000000000000004)));
    assert_eq!(rel[3], PathCmd::Close);

    let sci = parse_path("M 2.22222E-6 1.48148E-6 L 0.13333 0.39629 ");
    assert_eq!(sci.len(), 2);
    assert_eq!(sci[1], PathCmd::Line((0.13333, 0.39629)));

    // More numbers after M are lines; wrong text ends the path.
    assert_eq!(parse_path("M 0 0 1 1 2 2").len(), 3);
    assert_eq!(parse_path("M 0 0 L x y L 1 1").len(), 1);
    assert!(parse_path("").is_empty());
    assert!(parse_path("L 1").is_empty());
    let long = "L 0.1 0.1 ".repeat(5000);
    assert_eq!(
        parse_path(&format!("M 0 0 {long}")).len(),
        MAX_PATH_COMMANDS
    );
}

#[test]
fn a_flattened_path_is_walked_by_length() {
    let flat = flatten_path(&parse_path("M 0 0 L 1 0 L 1 3"));
    assert_eq!(point_along(&flat, 0.0), (0.0, 0.0));
    assert_eq!(point_along(&flat, 1.0), (1.0, 3.0));
    let (x, y) = point_along(&flat, 0.5);
    assert!((x - 1.0).abs() < 1e-9 && (y - 1.0).abs() < 1e-9);
    assert_eq!(point_along(&[], 0.5), (0.0, 0.0));
    assert_eq!(point_along(&[(2.0, 2.0)], 0.5), (2.0, 2.0));
    let curve = flatten_path(&parse_path("M 0 0 C 0 1 1 1 1 0"));
    assert_eq!(curve.len(), 17);
    assert_eq!(*curve.last().unwrap(), (1.0, 0.0));
}

#[test]
fn colours_mix() {
    assert_eq!(mix([0, 0, 0], [255, 255, 255], 0.5), [128, 128, 128]);
    assert_eq!(mix([10, 20, 30], [10, 20, 30], 0.7), [10, 20, 30]);
    assert_eq!(mix([0, 0, 0], [255, 0, 0], 2.0), [255, 0, 0]);
}

#[test]
fn attributes_have_names() {
    assert_eq!(Attr::from_name("ppt_x"), Attr::X);
    assert_eq!(Attr::from_name("style.visibility"), Attr::Visibility);
    assert_eq!(Attr::from_name("fillcolor"), Attr::FillColour);
    assert!(matches!(Attr::from_name("xshear"), Attr::Other(_)));
}
