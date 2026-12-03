//! The geometry of a shape as the file writes it: the adjust values of a
//! preset (`a:prstGeom` and its `a:avLst`) and custom paths (`a:custGeom`).
//!
//! Guide formulas other than plain numbers (`val 25000`) are not worked out:
//! an adjust value that is a formula is left out (the default is drawn), and
//! a custom geometry whose points name guides is drawn as the frame. Paths
//! are bounded like Writer's: [`aster_shapes::MAX_POINTS`] commands over all
//! paths.

use aster_shapes::{Cmd, CustomPath, MAX_POINTS, arc_to};

use crate::error::Result;
use crate::xml::{Tag, XmlReader, each_child};

/// After the `Open` of `a:prstGeom`: its adjust values, name and number.
pub(super) fn preset_adjust(reader: &mut XmlReader<'_>) -> Result<Vec<(String, f64)>> {
    let mut adjust = Vec::new();
    each_child(reader, |reader, list| {
        if !list.is("avLst") {
            return reader.skip();
        }
        each_child(reader, |reader, gd| {
            if gd.is("gd")
                && let (Some(name), Some(formula)) = (gd.attr("name"), gd.attr("fmla"))
                && let Some(value) = formula.trim().strip_prefix("val")
                && let Ok(value) = value.trim().parse::<f64>()
                && value.is_finite()
                && adjust.len() < 64
            {
                adjust.push((name, value));
            }
            reader.skip()
        })
    })?;
    Ok(adjust)
}

/// After the `Open` of `a:custGeom`: its paths; `None` when nothing is
/// left to draw or a number is a guide name.
pub(super) fn custom_geometry(reader: &mut XmlReader<'_>) -> Result<Option<Vec<CustomPath>>> {
    let mut paths = Vec::new();
    let mut left = MAX_POINTS;
    let mut ok = true;
    each_child(reader, |reader, list| {
        if !list.is("pathLst") {
            return reader.skip();
        }
        each_child(reader, |reader, path| {
            if !path.is("path") {
                return reader.skip();
            }
            match read_path(reader, &path, &mut left)? {
                Some(path) => paths.push(path),
                None => ok = false,
            }
            Ok(())
        })
    })?;
    paths.retain(|p: &CustomPath| !p.cmds.is_empty());
    Ok((ok && !paths.is_empty()).then_some(paths))
}

/// A point of a path: `a:pt` with plain numbers.
fn point(tag: &Tag<'_>) -> Option<(f64, f64)> {
    Some((tag.attr_f64("x")?, tag.attr_f64("y")?))
}

fn read_path(
    reader: &mut XmlReader<'_>,
    path: &Tag<'_>,
    left: &mut usize,
) -> Result<Option<CustomPath>> {
    let mut cmds: Vec<Cmd> = Vec::new();
    let mut current: Option<(f64, f64)> = None;
    let mut ok = true;
    each_child(reader, |reader, op| {
        let name = op.local().to_vec();
        let mut points: Vec<(f64, f64)> = Vec::new();
        // An arc has its numbers on the element itself.
        let arc = (name == b"arcTo")
            .then(|| {
                Some((
                    op.attr_f64("wR")?,
                    op.attr_f64("hR")?,
                    op.attr_f64("stAng")? / 60_000.0,
                    op.attr_f64("swAng")? / 60_000.0,
                ))
            })
            .flatten();
        each_child(reader, |reader, pt| {
            if pt.is("pt") {
                match point(&pt) {
                    Some(p) => points.push(p),
                    None => ok = false,
                }
            }
            reader.skip()
        })?;
        if cmds.len() >= *left {
            return Ok(());
        }
        match name.as_slice() {
            b"moveTo" => {
                if let Some(&p) = points.first() {
                    cmds.push(Cmd::Move(p));
                    current = Some(p);
                }
            }
            b"lnTo" => {
                if let Some(&p) = points.first() {
                    cmds.push(Cmd::Line(p));
                    current = Some(p);
                }
            }
            b"cubicBezTo" if points.len() >= 3 => {
                cmds.push(Cmd::Cubic(points[0], points[1], points[2]));
                current = Some(points[2]);
            }
            b"quadBezTo" if points.len() >= 2 => {
                cmds.push(Cmd::Quad(points[0], points[1]));
                current = Some(points[1]);
            }
            b"arcTo" => match (arc, current) {
                (Some((wr, hr, start, sweep)), Some(from)) => {
                    let curves = arc_to(from, wr, hr, start, sweep);
                    if let Some(end) = curves.last().and_then(Cmd::end) {
                        current = Some(end);
                    }
                    cmds.extend(curves);
                }
                (None, _) => ok = false,
                _ => {}
            },
            b"close" => cmds.push(Cmd::Close),
            _ => {}
        }
        Ok(())
    })?;
    if !ok {
        return Ok(None);
    }
    *left = left.saturating_sub(cmds.len());
    Ok(Some(CustomPath {
        w: path.attr_f64("w").unwrap_or(0.0).max(0.0),
        h: path.attr_f64("h").unwrap_or(0.0).max(0.0),
        cmds,
        fill: path.attr("fill").as_deref() != Some("none"),
        stroke: !matches!(path.attr("stroke").as_deref(), Some("0" | "false")),
    }))
}
