//! The geometry of a shape as the file writes it: the adjust values of a
//! preset (`a:prstGeom` and its `a:avLst`) and custom geometry
//! (`a:custGeom`).
//!
//! Guide formulas are worked out ([`aster_shapes::Guides`]) for the size
//! the shape has when it is read: the adjust values of a preset, and every
//! number of a custom geometry that is a guide name or a formula result
//! (`a:pt`, the numbers of `a:arcTo`, the text rectangle `a:rect`). So a
//! custom shape that is resized afterwards keeps the proportions it had
//! (its path is scaled with the frame); PowerPoint would work the guides
//! out again for the new size. Paths are bounded like Writer's:
//! [`aster_shapes::MAX_POINTS`] commands over all paths, and the guides are
//! bounded too.

use aster_shapes::{Cmd, CustomPath, Guides, MAX_POINTS, arc_to};

use crate::error::Result;
use crate::xml::{Tag, XmlReader, each_child};

/// The size guides are worked out for when the shape has no frame of its
/// own to read (it inherits one): an inch.
const FALLBACK: f64 = 914_400.0;

/// After the `Open` of `a:prstGeom`: its adjust values, name and number.
/// `size` is the frame (EMU) the formulas are worked out for.
pub(super) fn preset_adjust(
    reader: &mut XmlReader<'_>,
    size: Option<(f64, f64)>,
) -> Result<Vec<(String, f64)>> {
    let (w, h) = size.unwrap_or((FALLBACK, FALLBACK));
    let mut guides = Guides::new(w, h);
    let mut adjust = Vec::new();
    each_child(reader, |reader, list| {
        if !list.is("avLst") {
            return reader.skip();
        }
        each_child(reader, |reader, gd| {
            if gd.is("gd")
                && let (Some(name), Some(formula)) = (gd.attr("name"), gd.attr("fmla"))
                && adjust.len() < 64
                && guides.define(&name, &formula)
            {
                adjust.push((name.clone(), guides.value(&name)));
            }
            reader.skip()
        })
    })?;
    Ok(adjust)
}

/// A custom geometry as read.
pub(super) struct Custom {
    pub paths: Vec<CustomPath>,
    /// The text rectangle (`a:rect`) as fractions of the frame: left, top,
    /// right, bottom; `None` when it is the whole frame or not given.
    pub text_rect: Option<[f64; 4]>,
}

/// One step of a path with its numbers still as written.
struct RawOp {
    name: Vec<u8>,
    /// `wR`, `hR`, `stAng` and `swAng` of an arc.
    arc: Option<[String; 4]>,
    points: Vec<(String, String)>,
}

struct RawPath {
    w: f64,
    h: f64,
    fill: bool,
    stroke: bool,
    ops: Vec<RawOp>,
}

/// After the `Open` of `a:custGeom`: its paths and text rectangle; `None`
/// when nothing is left to draw. `size` is the shape's frame in EMU.
pub(super) fn custom_geometry(
    reader: &mut XmlReader<'_>,
    size: Option<(f64, f64)>,
) -> Result<Option<Custom>> {
    let (fw, fh) = size
        .filter(|s| s.0 > 0.0 && s.1 > 0.0)
        .unwrap_or((FALLBACK, FALLBACK));
    let mut guides = Guides::new(fw, fh);
    let mut definitions: Vec<(String, String)> = Vec::new();
    let mut raw: Vec<RawPath> = Vec::new();
    let mut rect: Option<[String; 4]> = None;
    let mut left = MAX_POINTS;
    each_child(reader, |reader, part| {
        match part.local() {
            b"avLst" | b"gdLst" => {
                each_child(reader, |reader, gd| {
                    if gd.is("gd")
                        && let (Some(name), Some(formula)) = (gd.attr("name"), gd.attr("fmla"))
                        && definitions.len() < aster_shapes::MAX_GUIDES
                    {
                        definitions.push((name, formula));
                    }
                    reader.skip()
                })?;
            }
            b"rect" => {
                let get = |n: &str| part.attr(n);
                if let (Some(l), Some(t), Some(r), Some(b)) =
                    (get("l"), get("t"), get("r"), get("b"))
                {
                    rect = Some([l, t, r, b]);
                }
                reader.skip()?;
            }
            b"pathLst" => {
                each_child(reader, |reader, path| {
                    if !path.is("path") {
                        return reader.skip();
                    }
                    if let Some(path) = read_path(reader, &path, &mut left)? {
                        raw.push(path);
                    }
                    Ok(())
                })?;
            }
            _ => reader.skip()?,
        }
        Ok(())
    })?;
    for (name, formula) in &definitions {
        guides.define(name, formula);
    }
    let paths: Vec<CustomPath> = raw
        .iter()
        .map(|path| resolve_path(path, &guides, (fw, fh)))
        .filter(|p| !p.cmds.is_empty())
        .collect();
    if paths.is_empty() {
        return Ok(None);
    }
    let text_rect = rect.and_then(|[l, t, r, b]| {
        let f = |token: &str, whole: f64| (guides.value(token) / whole).clamp(0.0, 1.0);
        let rect = [f(&l, fw), f(&t, fh), f(&r, fw), f(&b, fh)];
        let whole = rect == [0.0, 0.0, 1.0, 1.0];
        (rect[2] > rect[0] && rect[3] > rect[1] && !whole).then_some(rect)
    });
    Ok(Some(Custom { paths, text_rect }))
}

fn read_path(
    reader: &mut XmlReader<'_>,
    path: &Tag<'_>,
    left: &mut usize,
) -> Result<Option<RawPath>> {
    let mut ops: Vec<RawOp> = Vec::new();
    each_child(reader, |reader, op| {
        let name = op.local().to_vec();
        let arc = (name == b"arcTo").then(|| {
            ["wR", "hR", "stAng", "swAng"].map(|n| op.attr(n).unwrap_or_else(|| "0".to_owned()))
        });
        let mut points: Vec<(String, String)> = Vec::new();
        each_child(reader, |reader, pt| {
            if pt.is("pt")
                && let (Some(x), Some(y)) = (pt.attr("x"), pt.attr("y"))
                && points.len() < 3
            {
                points.push((x, y));
            }
            reader.skip()
        })?;
        if *left > 0 {
            *left -= 1;
            ops.push(RawOp { name, arc, points });
        }
        Ok(())
    })?;
    if ops.is_empty() {
        return Ok(None);
    }
    Ok(Some(RawPath {
        w: path.attr_f64("w").unwrap_or(0.0).max(0.0),
        h: path.attr_f64("h").unwrap_or(0.0).max(0.0),
        fill: path.attr("fill").as_deref() != Some("none"),
        stroke: !matches!(path.attr("stroke").as_deref(), Some("0" | "false")),
        ops,
    }))
}

/// The path with every number worked out. A path without its own size is
/// in the units of the frame, so it gets the frame's size and is scaled
/// with the frame.
fn resolve_path(path: &RawPath, guides: &Guides, frame: (f64, f64)) -> CustomPath {
    let point = |(x, y): &(String, String)| (guides.value(x), guides.value(y));
    let mut cmds: Vec<Cmd> = Vec::new();
    let mut current: Option<(f64, f64)> = None;
    for op in &path.ops {
        let first = op.points.first().map(point);
        match op.name.as_slice() {
            b"moveTo" => {
                if let Some(p) = first {
                    cmds.push(Cmd::Move(p));
                    current = Some(p);
                }
            }
            b"lnTo" => {
                if let Some(p) = first {
                    cmds.push(Cmd::Line(p));
                    current = Some(p);
                }
            }
            b"cubicBezTo" if op.points.len() >= 3 => {
                let (a, b, p) = (
                    point(&op.points[0]),
                    point(&op.points[1]),
                    point(&op.points[2]),
                );
                cmds.push(Cmd::Cubic(a, b, p));
                current = Some(p);
            }
            b"quadBezTo" if op.points.len() >= 2 => {
                let (a, p) = (point(&op.points[0]), point(&op.points[1]));
                cmds.push(Cmd::Quad(a, p));
                current = Some(p);
            }
            b"arcTo" => {
                if let (Some([wr, hr, st, sw]), Some(from)) = (&op.arc, current) {
                    let curves = arc_to(
                        from,
                        guides.value(wr),
                        guides.value(hr),
                        guides.value(st) / 60_000.0,
                        guides.value(sw) / 60_000.0,
                    );
                    if let Some(end) = curves.last().and_then(Cmd::end) {
                        current = Some(end);
                    }
                    cmds.extend(curves);
                }
            }
            b"close" => cmds.push(Cmd::Close),
            _ => {}
        }
    }
    CustomPath {
        w: if path.w > 0.0 { path.w } else { frame.0 },
        h: if path.h > 0.0 { path.h } else { frame.1 },
        cmds,
        fill: path.fill,
        stroke: path.stroke,
    }
}
