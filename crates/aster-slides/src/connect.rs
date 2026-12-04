//! Connectors that stick to shapes, and changing a shape into another.
//!
//! A line or connector (`p:cxnSp`) can have each of its two ends glued to a
//! connection site of a shape ([`Connection`]: the shape's [`Shape::uid`]
//! and the site's number, the index in the preset's connection list, see
//! `aster_shapes::connection_sites`). The glue is data of the connector
//! ([`Shape::connections`]: start, end); where the ends are drawn is the
//! connector's frame, turn and flips as always. What keeps the two in step
//! is [`Slide::settle_connections`], which an edit calls when it is done:
//!
//! - a connection to a shape that is not on the slide any more is cleared;
//! - a connector whose glued shape moved, was resized, turned, flipped or
//!   had its adjust values or kind changed is placed again so that its end
//!   is on the site ([`Slide::reroute`]);
//! - a connector that was moved, resized or turned by itself while the
//!   shape it is glued to stayed where it was is cut loose from that shape.
//!
//! Where both ends are glued, an elbow or curved connector is also given
//! the kind (`bentConnector2` to `5`, `curvedConnector2` to `5`), turn,
//! flips and adjust values that make its path leave and enter the two sites
//! the way they face; see [`route`]. A straight connector just gets a new
//! frame and flips.

use aster_shapes::{Cmd, preset};

use crate::{Frame, Geometry, Role, Shape, Slide};

/// One end of a connector glued to a site of a shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Connection {
    /// The [`Shape::uid`] of the shape.
    pub shape: u32,
    /// Which of the shape's connection sites (see [`Shape::connection_sites`]).
    pub site: u32,
}

/// The start of a connector in [`Shape::connections`].
pub const START: usize = 0;
/// The end of a connector in [`Shape::connections`].
pub const END: usize = 1;

/// A connection site as drawn on the slide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SitePoint {
    /// Where it is, in EMU on the slide.
    pub x: f64,
    pub y: f64,
    /// The way a connector leaves the shape there, clockwise from the right
    /// in degrees, turned and flipped with the shape: 0 right, 90 down,
    /// 180 left, 270 up.
    pub angle: f64,
}

/// A connector's frame is never thinner than this when it is routed (a
/// point), so that the adjust values, which are fractions of the frame, can
/// make it loop out.
const MIN_EXTENT: f64 = 12_700.0;
/// How far a connector runs out of a site before it turns, EMU.
const STUB: f64 = 228_600.0;

fn near_quarter(degrees: f64) -> Option<i32> {
    if !degrees.is_finite() {
        return None;
    }
    let turns = degrees.rem_euclid(360.0) / 90.0;
    ((turns - turns.round()).abs() < 1e-3).then(|| (turns.round() as i32).rem_euclid(4))
}

/// A direction as a unit step along an axis.
fn step_of(angle: f64) -> (f64, f64) {
    match ((angle / 90.0).round() as i32).rem_euclid(4) {
        0 => (1.0, 0.0),
        1 => (0.0, 1.0),
        2 => (-1.0, 0.0),
        _ => (0.0, -1.0),
    }
}

/// A point of a frame as drawn: flipped about the frame's centre, then
/// turned clockwise.
fn drawn_point(
    centre: (f64, f64),
    size: (f64, f64),
    rotation: f64,
    flips: (bool, bool),
    local: (f64, f64),
) -> (f64, f64) {
    let mut dx = local.0 - size.0 / 2.0;
    let mut dy = local.1 - size.1 / 2.0;
    if flips.0 {
        dx = -dx;
    }
    if flips.1 {
        dy = -dy;
    }
    let (sin, cos) = rotation.to_radians().sin_cos();
    (
        centre.0 + dx * cos - dy * sin,
        centre.1 + dx * sin + dy * cos,
    )
}

impl Shape {
    fn centre(&self) -> (f64, f64) {
        (
            self.frame.x as f64 + self.frame.width as f64 / 2.0,
            self.frame.y as f64 + self.frame.height as f64 / 2.0,
        )
    }

    /// A point of the frame (EMU from its top-left, before flips and turn)
    /// as it is drawn on the slide.
    pub fn drawn_point(&self, local: (f64, f64)) -> (f64, f64) {
        drawn_point(
            self.centre(),
            (self.frame.width as f64, self.frame.height as f64),
            self.rotation,
            (self.flip_h, self.flip_v),
            local,
        )
    }

    /// Whether this is a line or connector whose ends can be glued to
    /// shapes: a line of the slide itself that is (or will be written as) a
    /// `p:cxnSp`.
    pub fn can_connect(&self) -> bool {
        !self.inherited
            && self.geometry.is_line()
            && self.role == Role::Shape
            && self.source.as_ref().is_none_or(|s| s.connector)
    }

    /// Whether connectors can be glued to this shape: a shape, text box,
    /// placeholder or picture of the slide itself that is not a line.
    pub fn takes_connections(&self) -> bool {
        !self.inherited
            && !self.geometry.is_line()
            && matches!(
                self.role,
                Role::Shape | Role::Title | Role::Body | Role::Picture
            )
            && self.table.is_none()
            && self.chart.is_none()
    }

    /// Whether the connection sites of this shape are the standard's own
    /// (see `aster_shapes::has_own_sites`), not the four midpoints given to
    /// a shape this program does not know the sites of.
    pub fn sites_are_known(&self) -> bool {
        self.geometry
            .preset_name()
            .is_some_and(aster_shapes::has_own_sites)
    }

    /// The two ends of a line or connector as drawn on the slide: where it
    /// starts and where it ends.
    pub fn line_ends(&self) -> [(f64, f64); 2] {
        let (w, h) = (self.frame.width as f64, self.frame.height as f64);
        if self.geometry.preset_name() == Some("lineInv") {
            [self.drawn_point((0.0, h)), self.drawn_point((w, 0.0))]
        } else {
            [self.drawn_point((0.0, 0.0)), self.drawn_point((w, h))]
        }
    }

    /// The connection sites of the shape as drawn on the slide, in the order
    /// a connection's site number counts them. Empty for a shape that takes
    /// no connections. A shape whose kind has no sites of its own here
    /// (custom geometry, a preset not known) has the four midpoints of its
    /// frame: top, left, bottom, right.
    pub fn connection_sites(&self) -> Vec<SitePoint> {
        if !self.takes_connections() {
            return Vec::new();
        }
        let (w, h) = (self.frame.width as f64, self.frame.height as f64);
        let mut local = match self.geometry.preset_name() {
            Some(name) => aster_shapes::connection_sites(name, &self.adjust, w, h),
            None => Vec::new(),
        };
        if local.is_empty() {
            local = aster_shapes::connection_sites("rect", &[], w, h);
        }
        local
            .into_iter()
            .map(|site| {
                let (x, y) = self.drawn_point((site.x, site.y));
                let mut angle = site.angle;
                if self.flip_h {
                    angle = 180.0 - angle;
                }
                if self.flip_v {
                    angle = -angle;
                }
                SitePoint {
                    x,
                    y,
                    angle: (angle + self.rotation).rem_euclid(360.0),
                }
            })
            .collect()
    }

    /// Whether this shape can be changed into another preset (see
    /// [`Slide::change_shape`]): not a table, chart or diagram, not a shape
    /// of the layout or master; a line only into a line or connector and a
    /// shape only into a shape.
    pub fn can_change_shape(&self, name: &str) -> bool {
        if self.inherited
            || self.table.is_some()
            || self.chart.is_some()
            || matches!(self.role, Role::Table | Role::Chart | Role::Graphic)
        {
            return false;
        }
        aster_shapes::is_preset(name) && self.geometry.is_line() == aster_shapes::is_connector(name)
    }
}

/// How one end of a path is routed: the point, and the direction out of the
/// shape there (a unit step).
type End = ((f64, f64), (f64, f64));

/// How a connector between two sites is drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    /// 2 to 5: `bentConnector2` to `5` (or the curved ones).
    pub segments: u8,
    pub rotation: f64,
    pub flip_h: bool,
    pub flip_v: bool,
    pub frame: Frame,
    /// `adj1`, `adj2`, `adj3` as fractions of the frame (0.5 the middle), the
    /// first `segments - 2` of them are used.
    pub adjust: [f64; 3],
}

fn local_path(n: u8, w: f64, h: f64, adj: [f64; 3]) -> Vec<(f64, f64)> {
    let (x1, y2, x3) = (w * adj[0], h * adj[1], w * adj[2]);
    match n {
        2 => vec![(0.0, 0.0), (w, 0.0), (w, h)],
        3 => vec![(0.0, 0.0), (x1, 0.0), (x1, h), (w, h)],
        4 => vec![(0.0, 0.0), (x1, 0.0), (x1, y2), (w, y2), (w, h)],
        _ => vec![(0.0, 0.0), (x1, 0.0), (x1, y2), (x3, y2), (x3, h), (w, h)],
    }
}

/// Choose the kind, turn, flips, frame and adjust values of an elbow (or
/// curved) connector from the point `from` leaving in the direction `out`
/// to the point `to` that it enters against its direction `into`.
///
/// Every quarter-turn placement of the four kinds is tried with a few
/// adjust values (the middle; a stub outside the start or the end), and the
/// path with the fewest segments, then the shortest, that leaves `from` the
/// way it faces, arrives at `to` the way it faces and never turns back on
/// itself, is taken. A path between sites on a line gets a frame a point
/// wide that its adjust values loop out of. `None` when no placement fits
/// (it cannot happen for the four directions).
pub fn route(from: End, to: End) -> Option<Route> {
    let ((p0, d0), (p1, d1)) = (from, to);
    let mid = ((p0.0 + p1.0) / 2.0, (p0.1 + p1.1) / 2.0);
    let (dx, dy) = (p1.0 - p0.0, p1.1 - p0.1);
    let mut best: Option<((usize, f64), Route)> = None;
    for rotation in [0.0, 90.0] {
        let (w, h) = if rotation == 0.0 {
            (dx.abs().max(MIN_EXTENT), dy.abs().max(MIN_EXTENT))
        } else {
            (dy.abs().max(MIN_EXTENT), dx.abs().max(MIN_EXTENT))
        };
        for (flip_h, flip_v) in [(false, false), (true, false), (false, true), (true, true)] {
            let map = |p: (f64, f64)| drawn_point(mid, (w, h), rotation, (flip_h, flip_v), p);
            let (s, e) = (map((0.0, 0.0)), map((w, h)));
            let tol = MIN_EXTENT + 1.0;
            if (s.0 - p0.0).hypot(s.1 - p0.1) > tol || (e.0 - p1.0).hypot(e.1 - p1.1) > tol {
                continue;
            }
            let low = |len: f64| -STUB / len;
            let high = |len: f64| 1.0 + STUB / len;
            let pick = |len: f64| [0.5, low(len), high(len)];
            for n in 2..=5u8 {
                let combos: Vec<[f64; 3]> = match n {
                    2 => vec![[0.5; 3]],
                    3 => pick(w).iter().map(|&a| [a, 0.5, 0.5]).collect(),
                    4 => {
                        let mut v = Vec::new();
                        for &a in &pick(w) {
                            for &b in &pick(h) {
                                v.push([a, b, 0.5]);
                            }
                        }
                        v
                    }
                    _ => {
                        let mut v = Vec::new();
                        for &a in &pick(w) {
                            for &b in &pick(h) {
                                for &c in &pick(w) {
                                    v.push([a, b, c]);
                                }
                            }
                        }
                        v
                    }
                };
                for adjust in combos {
                    let points: Vec<(f64, f64)> =
                        local_path(n, w, h, adjust).into_iter().map(map).collect();
                    let Some(cost) = fits(&points, d0, d1) else {
                        continue;
                    };
                    let better = best
                        .as_ref()
                        .is_none_or(|(b, _)| cost.0 < b.0 || cost.0 == b.0 && cost.1 < b.1 - 1.0);
                    if better {
                        best = Some((
                            cost,
                            Route {
                                segments: n,
                                rotation,
                                flip_h,
                                flip_v,
                                frame: Frame::new(
                                    (mid.0 - w / 2.0).round() as i64,
                                    (mid.1 - h / 2.0).round() as i64,
                                    w.round() as i64,
                                    h.round() as i64,
                                ),
                                adjust,
                            },
                        ));
                    }
                }
            }
        }
    }
    best.map(|(_, route)| route)
}

/// Whether a path leaves its first point along `out`, arrives at its last
/// against `into` and has no turn back; the number of segments with a
/// length and the length.
fn fits(points: &[(f64, f64)], out: (f64, f64), into: (f64, f64)) -> Option<(usize, f64)> {
    let mut segments: Vec<(f64, f64)> = Vec::new();
    let mut length = 0.0;
    for pair in points.windows(2) {
        let (dx, dy) = (pair[1].0 - pair[0].0, pair[1].1 - pair[0].1);
        let len = dx.hypot(dy);
        if len > 1.0 {
            segments.push((dx / len, dy / len));
            length += len;
        }
    }
    let first = segments.first()?;
    let last = segments.last()?;
    let along = |a: (f64, f64), b: (f64, f64)| a.0 * b.0 + a.1 * b.1;
    if along(*first, out) < 0.99 || along(*last, (-into.0, -into.1)) < 0.99 {
        return None;
    }
    if segments.windows(2).any(|p| along(p[0], p[1]) < -0.99) {
        return None;
    }
    Some((segments.len(), length))
}

impl Slide {
    /// The index of the shape of the slide itself that has the id `uid`.
    pub fn shape_with_uid(&self, uid: u32) -> Option<usize> {
        if uid == 0 {
            return None;
        }
        self.shapes
            .iter()
            .position(|s| !s.inherited && s.uid == uid)
    }

    /// An id no shape of the slide has.
    pub fn fresh_uid(&self) -> u32 {
        self.shapes
            .iter()
            .filter(|s| !s.inherited)
            .map(|s| s.uid)
            .max()
            .unwrap_or(0)
            .saturating_add(1)
    }

    /// Give every shape of the slide itself an id of its own: a shape with
    /// none, and a shape with the id of an earlier one (a copy), get new
    /// ones, and a copy's connections go.
    pub fn assign_uids(&mut self) {
        let mut seen = std::collections::HashSet::new();
        let mut next = self.fresh_uid();
        for shape in &mut self.shapes {
            if shape.inherited {
                continue;
            }
            if shape.uid == 0 || !seen.insert(shape.uid) {
                shape.uid = next;
                next = next.saturating_add(1);
                seen.insert(shape.uid);
                shape.connections = [None, None];
            }
        }
    }

    /// The shapes a connection names, as indices, for a connector.
    fn glued(&self, connector: usize) -> [Option<(usize, SitePoint)>; 2] {
        let mut out = [None, None];
        let Some(shape) = self.shapes.get(connector) else {
            return out;
        };
        for (end, slot) in out.iter_mut().enumerate() {
            let Some(connection) = shape.connections[end] else {
                continue;
            };
            let Some(target) = self.shape_with_uid(connection.shape) else {
                continue;
            };
            if target == connector {
                continue;
            }
            if let Some(site) = self.shapes[target]
                .connection_sites()
                .get(connection.site as usize)
            {
                *slot = Some((target, *site));
            }
        }
        out
    }

    /// Clear the connections that cannot be: those of a shape that holds
    /// none, to a shape that is not there or takes none, or to a site it
    /// does not have.
    pub fn tidy_connections(&mut self) {
        let valid: Vec<[Option<Connection>; 2]> = (0..self.shapes.len())
            .map(|i| {
                let shape = &self.shapes[i];
                let mut kept = [None, None];
                if shape.can_connect() {
                    for (end, slot) in kept.iter_mut().enumerate() {
                        let Some(c) = shape.connections[end] else {
                            continue;
                        };
                        // A site this program does not know the shape has
                        // (it only has the midpoints here) stays, inert:
                        // the file may be right.
                        let valid = self
                            .shape_with_uid(c.shape)
                            .filter(|&t| t != i)
                            .is_some_and(|t| {
                                let target = &self.shapes[t];
                                (c.site as usize) < target.connection_sites().len()
                                    || !target.sites_are_known()
                            });
                        if valid {
                            *slot = Some(c);
                        }
                    }
                }
                kept
            })
            .collect();
        for (shape, kept) in self.shapes.iter_mut().zip(valid) {
            shape.connections = kept;
        }
    }

    /// For a slide just read: a connection that names a shape that is not on
    /// the slide is not one (a damaged or edited file); the model and what
    /// was read both forget it, so that the file's bytes stay as they are
    /// until an edit changes the connector.
    pub fn forget_dangling_connections(&mut self) {
        let uids: std::collections::HashSet<u32> = self
            .shapes
            .iter()
            .filter(|s| !s.inherited && s.uid != 0)
            .map(|s| s.uid)
            .collect();
        for shape in &mut self.shapes {
            for end in 0..2 {
                if shape.connections[end].is_some_and(|c| !uids.contains(&c.shape)) {
                    shape.connections[end] = None;
                    if let Some(source) = shape.source.as_mut() {
                        source.connections[end] = None;
                    }
                }
            }
        }
    }

    /// Glue an end of a connector to a site of a shape, or cut it loose
    /// (`None`). The connector is not moved: see [`Slide::reroute`].
    /// `false` when either is not what can be glued.
    pub fn connect(&mut self, connector: usize, end: usize, to: Option<(usize, u32)>) -> bool {
        if end > 1 || !self.shapes.get(connector).is_some_and(Shape::can_connect) {
            return false;
        }
        let Some((target, site)) = to else {
            self.shapes[connector].connections[end] = None;
            return true;
        };
        if target == connector
            || !self
                .shapes
                .get(target)
                .is_some_and(|s| (site as usize) < s.connection_sites().len())
        {
            return false;
        }
        if self.shapes[target].uid == 0 {
            self.assign_uids();
        }
        let uid = self.shapes[target].uid;
        self.shapes[connector].connections[end] = Some(Connection { shape: uid, site });
        true
    }

    /// The connection site nearest to a point (EMU on the slide) within
    /// `reach`, on a shape other than `except`: the shape, the site's number
    /// and where it is.
    pub fn nearest_site(
        &self,
        x: f64,
        y: f64,
        reach: f64,
        except: Option<usize>,
    ) -> Option<(usize, u32, SitePoint)> {
        let mut best: Option<(f64, usize, u32, SitePoint)> = None;
        for (i, shape) in self.shapes.iter().enumerate() {
            if Some(i) == except || !shape.takes_connections() {
                continue;
            }
            for (k, site) in shape.connection_sites().into_iter().enumerate() {
                let d = (site.x - x).hypot(site.y - y);
                if d <= reach && best.as_ref().is_none_or(|b| d <= b.0) {
                    best = Some((d, i, k as u32, site));
                }
            }
        }
        best.map(|(_, i, k, site)| (i, k, site))
    }

    /// The shapes that show their connection sites while a connector end is
    /// near `(x, y)`: those whose frame, grown by `reach` EMU, holds it, with
    /// their sites. `except` is the connector being dragged.
    pub fn sites_near(
        &self,
        x: f64,
        y: f64,
        reach: f64,
        except: Option<usize>,
    ) -> Vec<(usize, Vec<SitePoint>)> {
        let mut out = Vec::new();
        for (i, shape) in self.shapes.iter().enumerate() {
            if Some(i) == except || !shape.takes_connections() {
                continue;
            }
            let sites = shape.connection_sites();
            let (cx, cy) = shape.centre();
            let (hw, hh) = (
                shape.frame.width as f64 / 2.0 + reach,
                shape.frame.height as f64 / 2.0 + reach,
            );
            // In the shape's own axes.
            let (sin, cos) = (-shape.rotation).to_radians().sin_cos();
            let (dx, dy) = (x - cx, y - cy);
            let (lx, ly) = (dx * cos - dy * sin, dx * sin + dy * cos);
            if lx.abs() <= hw && ly.abs() <= hh {
                out.push((i, sites));
            }
        }
        out
    }

    /// Move one end of a connector to a point of the slide (EMU) while it is
    /// dragged: glued to the site `snap` (shape index and site number) when
    /// there is one, else free there and cut loose. The other end stays where
    /// it is (and stays glued). `false` when nothing changed or the shape is
    /// not a connector.
    pub fn drag_end(
        &mut self,
        connector: usize,
        end: usize,
        point: (f64, f64),
        snap: Option<(usize, u32)>,
    ) -> bool {
        if end > 1 || !self.shapes.get(connector).is_some_and(Shape::can_connect) {
            return false;
        }
        let was = self.shapes[connector].clone();
        match snap {
            Some(to) => {
                if !self.connect(connector, end, Some(to)) {
                    return false;
                }
                self.reroute(connector);
            }
            None => {
                let mut ends = was.line_ends();
                ends[end] = point;
                self.shapes[connector].connections[end] = None;
                if point.0.is_finite() && point.1.is_finite() {
                    place_ends(&mut self.shapes[connector], ends[START], ends[END]);
                }
            }
        }
        self.shapes[connector] != was
    }

    /// Cut every connection to the shape of the id `uid`.
    pub fn disconnect_from(&mut self, uid: u32) {
        for shape in &mut self.shapes {
            for slot in &mut shape.connections {
                if slot.is_some_and(|c| c.shape == uid) {
                    *slot = None;
                }
            }
        }
    }

    /// Place a connector again so that its glued ends are on their sites.
    /// A connector with both ends glued is routed (see [`route`]) when it is
    /// an elbow or curved one, and just stretched between the two points when
    /// it is a straight one; with one end glued, that end moves and the other
    /// stays where it is, and the connector keeps its kind and turn.
    /// Returns whether anything changed.
    pub fn reroute(&mut self, connector: usize) -> bool {
        if !self.shapes.get(connector).is_some_and(Shape::can_connect) {
            return false;
        }
        let glued = self.glued(connector);
        let shape = &self.shapes[connector];
        let ends = shape.line_ends();
        let mut wanted = ends;
        for (end, slot) in glued.iter().enumerate() {
            if let Some((_, site)) = slot {
                wanted[end] = (site.x, site.y);
            }
        }
        // Already there: ends on their sites and, for an elbow connector
        // glued at both ends, a path that leaves and enters the way the
        // sites face.
        let on_sites = glued.iter().enumerate().all(|(end, slot)| {
            slot.is_none_or(|(_, site)| {
                (ends[end].0 - site.x).abs() <= MIN_EXTENT / 2.0 + 1.0
                    && (ends[end].1 - site.y).abs() <= MIN_EXTENT / 2.0 + 1.0
            })
        });
        if on_sites {
            let facing = match (glued[START], glued[END]) {
                (Some((_, a)), Some((_, b))) if matches!(&shape.geometry, Geometry::Other(n) if n.starts_with("bent")) =>
                {
                    let points = path_points(shape);
                    fits(&points, step_of(a.angle), step_of(b.angle)).is_some()
                }
                _ => true,
            };
            if facing {
                return false;
            }
        }
        let mut next = shape.clone();
        match (glued[START], glued[END]) {
            (None, None) => return false,
            (Some((_, a)), Some((_, b))) if elbowed(&shape.geometry) => {
                let curved =
                    matches!(&shape.geometry, Geometry::Other(n) if n.starts_with("curved"));
                let route = route(
                    ((a.x, a.y), step_of(a.angle)),
                    ((b.x, b.y), step_of(b.angle)),
                );
                match route {
                    Some(r) => apply_route(&mut next, &r, curved),
                    None => place_ends(&mut next, wanted[START], wanted[END]),
                }
            }
            _ => place_ends(&mut next, wanted[START], wanted[END]),
        }
        let changed = next.frame != shape.frame
            || next.rotation != shape.rotation
            || next.flip_h != shape.flip_h
            || next.flip_v != shape.flip_v
            || next.geometry != shape.geometry
            || next.adjust != shape.adjust;
        if changed {
            self.shapes[connector] = next;
        }
        changed
    }

    /// What an edit leaves to do for connections, given the slide as it was
    /// before the edit (`before`): shapes new to the slide get ids, the
    /// connections to shapes that are gone are cut, connectors whose glued
    /// shape changed follow it, and a connector that changed by itself is cut
    /// loose from shapes that did not (`keep`: a connector that is not,
    /// because one of its ends is being dragged). Returns whether anything
    /// changed.
    pub fn settle_connections(&mut self, before: &Slide, keep: Option<usize>) -> bool {
        let start = self.clone_connections();
        let mut changed = false;
        self.assign_uids();
        self.tidy_connections();
        let mut follow: Vec<usize> = Vec::new();
        for i in 0..self.shapes.len() {
            if !self.shapes[i].can_connect() || self.shapes[i].connections == [None, None] {
                continue;
            }
            let uid = self.shapes[i].uid;
            let old = before
                .shape_with_uid(uid)
                .and_then(|b| before.shapes.get(b))
                .filter(|b| same_kind(b, &self.shapes[i]));
            let own_change = old.is_none_or(|b| pose_of(b) != pose_of(&self.shapes[i]));
            let mut needs = false;
            for end in 0..2 {
                let Some(c) = self.shapes[i].connections[end] else {
                    continue;
                };
                let was = old.is_some_and(|b| b.connections[end] == Some(c));
                let target_changed = !was || {
                    let now = self.shape_with_uid(c.shape).map(|t| &self.shapes[t]);
                    let then = before
                        .shape_with_uid(c.shape)
                        .and_then(|t| before.shapes.get(t));
                    match (now, then) {
                        (Some(n), Some(t)) => target_state(n) != target_state(t),
                        _ => true,
                    }
                };
                if target_changed {
                    needs = true;
                } else if own_change
                    && keep != Some(i)
                    && old.is_some()
                    && !self.end_on_site(i, end)
                {
                    // Moved by itself, and the end is not on its site any
                    // more (a connector that follows its shapes while they are
                    // dragged is on its sites): cut loose.
                    self.shapes[i].connections[end] = None;
                    changed = true;
                }
            }
            if needs {
                follow.push(i);
            }
        }
        for i in follow {
            changed |= self.reroute(i);
        }
        changed || self.clone_connections() != start
    }

    /// Whether an end of a connector sits on the site it is glued to.
    fn end_on_site(&self, connector: usize, end: usize) -> bool {
        let Some((_, site)) = self.glued(connector)[end] else {
            return false;
        };
        let at = self.shapes[connector].line_ends()[end];
        (at.0 - site.x).abs() <= MIN_EXTENT / 2.0 + 1.0
            && (at.1 - site.y).abs() <= MIN_EXTENT / 2.0 + 1.0
    }

    fn clone_connections(&self) -> Vec<(u32, [Option<Connection>; 2])> {
        self.shapes.iter().map(|s| (s.uid, s.connections)).collect()
    }

    /// Everything an edit leaves to do for what depends on shapes' places,
    /// given the slide as it was before it: ids for new shapes, the frames
    /// of groups ([`Slide::settle_groups`]) and the connectors
    /// ([`Slide::settle_connections`]). Returns whether anything changed.
    pub fn settle_after_edit(&mut self, before: &Slide, keep: Option<usize>) -> bool {
        self.assign_uids();
        let mut changed = self.settle_groups(before);
        changed |= self.settle_connections(before, keep);
        changed
    }

    /// The shapes from `first` on are copies just added (pasted or
    /// duplicated): they get ids of their own, and a connector among them
    /// that is glued to shapes among them is glued to the copies; any other
    /// connection is cut.
    pub fn renumber_copies(&mut self, first: usize) {
        let mut next = self.fresh_uid();
        let mut map: Vec<(u32, u32)> = Vec::new();
        for shape in self.shapes.iter_mut().skip(first) {
            if shape.inherited {
                continue;
            }
            if shape.uid != 0 {
                map.push((shape.uid, next));
            }
            shape.uid = next;
            next = next.saturating_add(1);
        }
        for shape in self.shapes.iter_mut().skip(first) {
            for slot in &mut shape.connections {
                *slot = slot.and_then(|c| {
                    map.iter()
                        .find(|(old, _)| *old == c.shape)
                        .map(|(_, new)| Connection {
                            shape: *new,
                            site: c.site,
                        })
                });
            }
        }
    }

    // --- Changing a shape into another ---

    /// Change the shapes at `indices` into the preset `name`: only the
    /// geometry changes (the adjust values go); frame, fill, outline, text
    /// and the rest stay. Shapes that cannot change (see
    /// [`Shape::can_change_shape`]) are left; returns how many changed.
    pub fn change_shape(&mut self, indices: &[usize], name: &str) -> usize {
        let mut changed = 0;
        for &i in indices {
            let Some(shape) = self.shapes.get_mut(i) else {
                continue;
            };
            if !shape.can_change_shape(name) {
                continue;
            }
            let geometry = Geometry::from_preset(name);
            if shape.geometry == geometry && shape.adjust.is_empty() {
                continue;
            }
            shape.geometry = geometry;
            shape.adjust = Vec::new();
            shape.text_rect = None;
            changed += 1;
        }
        changed
    }
}

fn elbowed(geometry: &Geometry) -> bool {
    matches!(geometry, Geometry::Other(n) if n.starts_with("bent") || n.starts_with("curved"))
}

fn same_kind(a: &Shape, b: &Shape) -> bool {
    a.geometry.is_line() == b.geometry.is_line()
}

fn pose_of(s: &Shape) -> (Frame, i64, bool, bool) {
    (
        s.frame,
        (s.rotation.rem_euclid(360.0) * 60_000.0).round() as i64,
        s.flip_h,
        s.flip_v,
    )
}

/// What a shape's sites depend on.
/// What decides where a shape's connection sites are: its pose, its kind and
/// its adjust values.
type TargetState = (Frame, i64, bool, bool, Option<String>, Vec<(String, i64)>);

fn target_state(s: &Shape) -> TargetState {
    let (frame, rot, fh, fv) = pose_of(s);
    (
        frame,
        rot,
        fh,
        fv,
        s.geometry.preset_name().map(str::to_owned),
        s.adjust
            .iter()
            .map(|(n, v)| (n.clone(), v.round() as i64))
            .collect(),
    )
}

/// Put a line between two points on the slide, keeping its quarter turn
/// (any other turn goes) and its kind.
fn place_ends(shape: &mut Shape, p0: (f64, f64), p1: (f64, f64)) {
    let quarter = if matches!(shape.geometry, Geometry::Line) {
        Some(0)
    } else {
        near_quarter(shape.rotation)
    };
    let rotation = f64::from(quarter.unwrap_or(0)) * 90.0;
    let (dx, dy) = (p1.0 - p0.0, p1.1 - p0.1);
    let (sin, cos) = (-rotation).to_radians().sin_cos();
    let (lx, ly) = (dx * cos - dy * sin, dx * sin + dy * cos);
    let mid = ((p0.0 + p1.0) / 2.0, (p0.1 + p1.1) / 2.0);
    let (w, h) = (lx.abs(), ly.abs());
    shape.rotation = rotation;
    shape.flip_h = lx < -0.5;
    shape.flip_v = ly < -0.5;
    shape.frame = Frame::new(
        (mid.0 - w / 2.0).round() as i64,
        (mid.1 - h / 2.0).round() as i64,
        w.round() as i64,
        h.round() as i64,
    );
}

fn apply_route(shape: &mut Shape, route: &Route, curved: bool) {
    shape.geometry = Geometry::Other(format!(
        "{}Connector{}",
        if curved { "curved" } else { "bent" },
        route.segments
    ));
    shape.rotation = route.rotation;
    shape.flip_h = route.flip_h;
    shape.flip_v = route.flip_v;
    shape.frame = route.frame;
    shape.adjust = (0..route.segments.saturating_sub(2) as usize)
        .filter_map(|k| {
            let value = (route.adjust[k] * 100_000.0).round();
            (value != 50_000.0).then(|| (format!("adj{}", k + 1), value))
        })
        .collect();
    shape.text_rect = None;
}

impl Geometry {
    /// The geometry of the preset `name`.
    pub fn from_preset(name: &str) -> Geometry {
        match name {
            "rect" => Geometry::Rect,
            "roundRect" => Geometry::RoundRect,
            "ellipse" => Geometry::Ellipse,
            "line" | "straightConnector1" => Geometry::Line,
            other => Geometry::Other(other.to_owned()),
        }
    }
}

/// Where the path of a connector placed as `shape` runs, as points on the
/// slide: for tests and for drawing hints. The curves are followed by their
/// end points only.
pub fn path_points(shape: &Shape) -> Vec<(f64, f64)> {
    let Some(name) = shape.geometry.preset_name() else {
        return Vec::new();
    };
    let (w, h) = (shape.frame.width as f64, shape.frame.height as f64);
    let Some(paths) = preset(name, &shape.adjust, w, h) else {
        return Vec::new();
    };
    paths
        .iter()
        .flat_map(|p| p.cmds.iter())
        .filter_map(Cmd::end)
        .map(|p| shape.drawn_point(p))
        .collect()
}

#[cfg(test)]
#[path = "connect_tests.rs"]
mod tests;
