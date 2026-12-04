//! The behaviours of an animation effect: what its child time nodes do.
//!
//! `p:set`, `p:anim`, `p:animEffect`, `p:animScale`, `p:animRot`,
//! `p:animMotion` and `p:animClr` are read into
//! [`aster_slides::behave::Behaviour`]s; sound, video and commands are kept
//! as "other" and do nothing. A node that does not make sense reads as
//! "other" (never as an error), and the number of behaviours is bounded.

use aster_slides::behave::{
    Attr, Behaviour, BehaviourKind, Calc, Colour, Expr, Filter, Key, MAX_BEHAVIOURS, MAX_KEYS,
    Repeat, SetValue, Timing, parse_path,
};
use aster_slides::show::MAX_DURATION_MS;

use super::show::Node;

/// The behaviours in the child list of an effect's `p:cTn`.
pub(super) fn behaviours_of(effect: &Node) -> Vec<Behaviour> {
    let Some(list) = effect.kid("childTnLst") else {
        return Vec::new();
    };
    // The effect's own speeding up and slowing down (PowerPoint's "smooth
    // start" and "smooth end") is given to the behaviours that start with
    // it and say nothing of their own.
    let (accel, decel) = (ratio(effect, "accel"), ratio(effect, "decel"));
    let inherited_hold = effect.attr("fill").map(|f| f != "remove");
    list.kids
        .iter()
        .filter(|k| {
            matches!(
                k.name.as_str(),
                "set"
                    | "anim"
                    | "animEffect"
                    | "animScale"
                    | "animRot"
                    | "animMotion"
                    | "animClr"
                    | "cmd"
                    | "audio"
                    | "video"
            )
        })
        .take(MAX_BEHAVIOURS)
        .map(|node| {
            let mut timing = timing_of(node, inherited_hold);
            if timing.delay_ms == 0 && timing.accel == 0.0 && timing.decel == 0.0 {
                timing.accel = accel;
                timing.decel = decel;
            }
            Behaviour {
                timing,
                kind: kind_of(node),
            }
        })
        .collect()
}

fn ratio(node: &Node, name: &str) -> f32 {
    node.attr(name)
        .and_then(|v| v.trim().parse::<f32>().ok())
        .map_or(0.0, |v| (v / 100_000.0).clamp(0.0, 1.0))
}

/// The time part of a behaviour: its `p:cBhvr/p:cTn`.
fn timing_of(node: &Node, inherited_hold: Option<bool>) -> Timing {
    let mut timing = Timing::default();
    let Some(ctn) = node.kid("cBhvr").and_then(|b| b.kid("cTn")) else {
        return timing;
    };
    timing.duration_ms = ctn.number("dur").map_or(1, |d| d.clamp(1, MAX_DURATION_MS));
    timing.delay_ms = ctn
        .kid("stCondLst")
        .into_iter()
        .flat_map(|l| &l.kids)
        .find_map(|c| c.number("delay"))
        .unwrap_or(0)
        .min(MAX_DURATION_MS);
    timing.accel = ratio(ctn, "accel");
    timing.decel = ratio(ctn, "decel");
    timing.auto_rev = matches!(ctn.attr("autoRev"), Some("1" | "true"));
    timing.repeat = Repeat::from_attr(ctn.attr("repeatCount"));
    timing.hold = match ctn.attr("fill") {
        Some("remove") => false,
        Some(_) => true,
        None => inherited_hold.unwrap_or(true),
    };
    timing
}

fn kind_of(node: &Node) -> BehaviourKind {
    match node.name.as_str() {
        "set" => set_of(node),
        "anim" => anim_of(node),
        "animEffect" => BehaviourKind::Filter {
            filter: Filter::parse(node.attr("filter").unwrap_or("fade")),
            enter: node.attr("transition") != Some("out"),
        },
        "animScale" => BehaviourKind::Scale {
            from: scale_of(node.kid("from")),
            to: scale_of(node.kid("to")),
            by: scale_of(node.kid("by")),
        },
        "animRot" => BehaviourKind::Rotate {
            from: degrees(node.attr("from")),
            to: degrees(node.attr("to")),
            by: degrees(node.attr("by")),
        },
        "animMotion" => {
            let path = parse_path(node.attr("path").unwrap_or(""));
            if path.is_empty() {
                BehaviourKind::Other
            } else {
                BehaviourKind::Motion { path }
            }
        }
        "animClr" => BehaviourKind::Colour {
            attr: attr_of(node),
            from: colour_of(node.kid("from")),
            to: colour_of(node.kid("to")),
            by: node.kid("by").and_then(by_of),
        },
        _ => BehaviourKind::Other,
    }
}

/// The attribute a behaviour changes: the first of its `attrNameLst`.
fn attr_of(node: &Node) -> Attr {
    node.kid("cBhvr")
        .and_then(|b| b.kid("attrNameLst"))
        .and_then(|l| l.kids.first())
        .map_or_else(|| Attr::Other(String::new()), |n| Attr::from_name(&n.text))
}

/// An `x`/`y` pair of `p:from`, `p:to` or `p:by` of a scale, in thousandths
/// of a percent, as ratios.
fn scale_of(node: Option<&Node>) -> Option<(f64, f64)> {
    let node = node?;
    let get = |name: &str| {
        node.attr(name)
            .and_then(|v| v.trim().parse::<f64>().ok())
            .map(|v| (v / 100_000.0).clamp(-1000.0, 1000.0))
    };
    Some((get("x")?, get("y")?))
}

/// Angles are in 60 000ths of a degree.
fn degrees(value: Option<&str>) -> Option<f64> {
    let n = value?.trim().parse::<f64>().ok()?;
    n.is_finite()
        .then(|| (n / 60_000.0).clamp(-36_000.0, 36_000.0))
}

fn set_of(node: &Node) -> BehaviourKind {
    let attr = attr_of(node);
    let Some(to) = node.kid("to") else {
        return BehaviourKind::Other;
    };
    let word = to.kids.first();
    let value = match (&attr, word) {
        (Attr::Visibility, Some(w)) => match w.attr("val") {
            Some("visible") => SetValue::Visible(true),
            Some("hidden") => SetValue::Visible(false),
            _ => SetValue::Other,
        },
        (Attr::FillColour | Attr::LineColour | Attr::TextColour, _) => {
            colour_of(Some(to)).map_or(SetValue::Other, SetValue::Colour)
        }
        (Attr::Other(_), _) => SetValue::Other,
        (_, Some(w)) => w
            .attr("val")
            .and_then(Expr::parse)
            .map_or(SetValue::Other, SetValue::Number),
        (_, None) => SetValue::Other,
    };
    BehaviourKind::Set { attr, value }
}

fn anim_of(node: &Node) -> BehaviourKind {
    // Animated colours and strings are not numbers.
    if matches!(node.attr("valueType"), Some("clr" | "str")) {
        return BehaviourKind::Other;
    }
    let attr = attr_of(node);
    let calc = match node.attr("calcmode") {
        Some("discrete") => Calc::Discrete,
        Some("fmla") => Calc::Formula,
        _ => Calc::Linear,
    };
    let keys = node
        .kid("tavLst")
        .into_iter()
        .flat_map(|l| &l.kids)
        .filter(|k| k.name == "tav")
        .take(MAX_KEYS)
        .map(|tav| Key {
            at: tav
                .attr("tm")
                .and_then(|t| t.trim().parse::<f32>().ok())
                .map_or(0.0, |t| (t / 100_000.0).clamp(0.0, 1.0)),
            value: tav
                .kid("val")
                .and_then(|v| v.kids.first())
                .and_then(|v| v.attr("val"))
                .and_then(Expr::parse),
            formula: tav.attr("fmla").and_then(Expr::parse),
        })
        .collect();
    let expr = |name: &str| node.attr(name).and_then(Expr::parse);
    BehaviourKind::Anim {
        attr,
        calc,
        keys,
        from: expr("from"),
        to: expr("to"),
        by: expr("by"),
        sum: node.kid("cBhvr").and_then(|b| b.attr("additive")) == Some("sum"),
    }
}

/// The colour inside a `p:from` or `p:to` (or a `p:to` of a `p:set`).
fn colour_of(node: Option<&Node>) -> Option<Colour> {
    let inner = node?.kids.first()?;
    match inner.name.as_str() {
        "srgbClr" => {
            let hex = inner.attr("val")?;
            (hex.len() == 6).then_some(())?;
            let n = u32::from_str_radix(hex, 16).ok()?;
            Some(Colour::Rgb([(n >> 16) as u8, (n >> 8) as u8, n as u8]))
        }
        "schemeClr" => inner
            .attr("val")
            .map(|name| Colour::Scheme(name.to_owned())),
        "prstClr" => match inner.attr("val")? {
            "black" => Some(Colour::Rgb([0, 0, 0])),
            "white" => Some(Colour::Rgb([255, 255, 255])),
            "red" => Some(Colour::Rgb([255, 0, 0])),
            "green" => Some(Colour::Rgb([0, 128, 0])),
            "blue" => Some(Colour::Rgb([0, 0, 255])),
            "yellow" => Some(Colour::Rgb([255, 255, 0])),
            _ => None,
        },
        _ => None,
    }
}

/// `p:by` of a colour: `p:rgb r g b` in thousandths of a percent.
fn by_of(node: &Node) -> Option<[f64; 3]> {
    let rgb = node.kid("rgb")?;
    let get = |name: &str| {
        rgb.attr(name)
            .and_then(|v| v.trim().parse::<f64>().ok())
            .map(|v| (v / 100_000.0).clamp(-1.0, 1.0))
    };
    Some([get("r")?, get("g")?, get("b")?])
}

/// Give theme colours in the behaviours their RGB with `theme`, which maps
/// a scheme name (`accent1`, `tx1`, `bg2` ...) to a colour; one it cannot
/// map reads as no colour (the behaviour then does nothing).
pub(super) fn resolve_colours(
    steps: &mut [aster_slides::Step],
    theme: &dyn Fn(&str) -> Option<[u8; 3]>,
) {
    let resolve = |colour: &mut Option<Colour>| {
        if let Some(Colour::Scheme(name)) = colour {
            *colour = theme(name).map(Colour::Rgb);
        }
    };
    for effect in steps.iter_mut().flat_map(|s| &mut s.effects) {
        for behaviour in &mut effect.behaviours {
            let mut dropped = false;
            match &mut behaviour.kind {
                BehaviourKind::Colour { from, to, .. } => {
                    resolve(from);
                    resolve(to);
                }
                BehaviourKind::Set {
                    value: SetValue::Colour(colour),
                    ..
                } => {
                    let mut one = Some(colour.clone());
                    resolve(&mut one);
                    match one {
                        Some(c) => *colour = c,
                        None => dropped = true,
                    }
                }
                _ => {}
            }
            if dropped {
                behaviour.kind = BehaviourKind::Other;
            }
        }
    }
}
