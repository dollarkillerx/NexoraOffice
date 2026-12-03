//! Charts of the newer kind (Office 2016, the "chartex" part type) and the
//! numbers they are drawn from.
//!
//! The reader (`aster-ooxml`) fills an [`ExChart`] from the values the part
//! saved; this module holds the model and the calculations a drawing needs
//! that are not drawing: the bins of a histogram, the quartiles of a box,
//! the running total of a waterfall, the tiles of a treemap and the arcs of
//! a sunburst. Quartiles follow `QUARTILE.EXC` or `QUARTILE.INC`; a
//! waterfall's total bar takes its own value. Everything is bounded: points, bins, levels and nodes are
//! clamped, nothing here panics on odd numbers.

use std::collections::HashMap;

use crate::style::Rgba;

/// Most series read from one chart.
pub const MAX_EX_SERIES: usize = 16;
/// Most points read for one dimension.
pub const MAX_EX_POINTS: usize = 50_000;
/// Most levels of a hierarchy kept.
pub const MAX_EX_LEVELS: usize = 4;
/// Most bins of a histogram.
pub const MAX_BINS: usize = 1_000;
/// Most nodes of a treemap or sunburst.
pub const MAX_NODES: usize = 20_000;
/// Most groups of a box chart.
pub const MAX_GROUPS: usize = 200;

/// What the chart is, from the `layoutId` of its series.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExKind {
    Waterfall,
    Funnel,
    /// Columns of binned values or of values added up by category; with a
    /// Pareto line when [`ExChart::pareto`] says so.
    Histogram,
    BoxWhisker,
    Treemap,
    Sunburst,
}

/// How a histogram cuts its values.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Binning {
    /// Width of a bin.
    pub size: Option<f64>,
    /// Number of bins, when no width is given.
    pub count: Option<usize>,
    /// Intervals are closed on the left (`[a, b)`); the file's default is
    /// closed on the right (`(a, b]`).
    pub closed_left: bool,
    /// Values up to this one go into a bin of their own.
    pub underflow: Option<f64>,
    /// Values above this one go into a bin of their own.
    pub overflow: Option<f64>,
}

/// What a series' data labels show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct ExLabels {
    pub value: bool,
    pub category: bool,
    pub series: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExSeries {
    pub name: Option<String>,
    /// The categories, one `Vec` per level, the lowest (leaf) level first.
    /// A point nobody named is `None`; in the upper levels of a hierarchy
    /// only the first row of a group is named.
    pub levels: Vec<Vec<Option<String>>>,
    /// The values; `NaN` where there is none.
    pub values: Vec<f64>,
    /// The workbook ranges the file names (`Sheet1!$B$2:$B$9`); a workbook
    /// shows the cells' current values in place of the saved ones.
    pub value_formula: Option<String>,
    pub category_formula: Option<String>,
    /// The number format the file saved with the values.
    pub value_format: Option<String>,
    pub fill: Option<Rgba>,
    pub point_fills: Vec<(usize, Rgba)>,
    /// Points set as totals (waterfall).
    pub subtotals: Vec<usize>,
    pub binning: Option<Binning>,
    /// Quartiles by `QUARTILE.INC` rather than `QUARTILE.EXC`.
    pub quartile_inclusive: bool,
    pub mean_marker: bool,
    pub mean_line: bool,
    pub outliers: bool,
    pub inner_points: bool,
    /// Lines between the bars of a waterfall.
    pub connector_lines: bool,
    pub labels: ExLabels,
    /// The number format of the data labels.
    pub label_format: Option<String>,
}

impl Default for ExSeries {
    fn default() -> Self {
        Self {
            name: None,
            levels: Vec::new(),
            values: Vec::new(),
            value_formula: None,
            category_formula: None,
            value_format: None,
            fill: None,
            point_fills: Vec::new(),
            subtotals: Vec::new(),
            binning: None,
            quartile_inclusive: false,
            mean_marker: true,
            mean_line: false,
            outliers: true,
            inner_points: false,
            connector_lines: true,
            labels: ExLabels::default(),
            label_format: None,
        }
    }
}

/// An axis of a chart of the newer kind.
#[derive(Clone, Debug, PartialEq)]
pub struct ExAxis {
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub major_unit: Option<f64>,
    pub title: Option<String>,
    pub format: Option<String>,
    pub gridlines: bool,
    pub deleted: bool,
}

impl Default for ExAxis {
    fn default() -> Self {
        Self {
            min: None,
            max: None,
            major_unit: None,
            title: None,
            format: None,
            gridlines: true,
            deleted: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExChart {
    pub kind: ExKind,
    pub series: Vec<ExSeries>,
    /// A cumulative line over the columns (`paretoLine`).
    pub pareto: bool,
    /// The value axis (the vertical one; for a funnel there is none).
    pub value_axis: ExAxis,
    pub category_axis: ExAxis,
}

impl ExChart {
    pub fn new(kind: ExKind) -> Self {
        Self {
            kind,
            series: Vec::new(),
            pareto: false,
            value_axis: ExAxis::default(),
            category_axis: ExAxis {
                gridlines: false,
                ..ExAxis::default()
            },
        }
    }
}

impl ExSeries {
    /// The name of a point: the lowest level's text.
    pub fn category(&self, row: usize) -> Option<&str> {
        self.levels
            .first()
            .and_then(|l| l.get(row))
            .and_then(|t| t.as_deref())
    }
}

// ---------------------------------------------------------------------
// Waterfall

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepKind {
    Increase,
    Decrease,
    Total,
}

/// One bar of a waterfall: from `from` to `to` on the value axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub from: f64,
    pub to: f64,
    pub kind: StepKind,
}

/// The bars of a waterfall. Each value moves the running total; a point set
/// as a total is a bar from nothing to its own value and the running total
/// goes on from there. A missing value is a step of nothing.
pub fn waterfall(values: &[f64], subtotals: &[usize]) -> Vec<Step> {
    let mut running = 0.0;
    let mut out = Vec::with_capacity(values.len().min(MAX_EX_POINTS));
    for (i, &v) in values.iter().enumerate().take(MAX_EX_POINTS) {
        let v = if v.is_finite() { v } else { 0.0 };
        if subtotals.contains(&i) {
            out.push(Step {
                from: 0.0,
                to: v,
                kind: StepKind::Total,
            });
            running = v;
        } else {
            out.push(Step {
                from: running,
                to: running + v,
                kind: if v >= 0.0 {
                    StepKind::Increase
                } else {
                    StepKind::Decrease
                },
            });
            running += v;
        }
    }
    out
}

// ---------------------------------------------------------------------
// Histogram and Pareto

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinKind {
    Underflow,
    Regular,
    Overflow,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bin {
    pub lo: f64,
    pub hi: f64,
    pub count: usize,
    pub kind: BinKind,
    /// The interval as Excel writes it: `[1, 5]`, `(5, 9]`, `≤ 0`, `> 20`.
    pub label: String,
}

/// A bin width by Scott's rule: `3.49 * s / n^(1/3)` with `s` the sample
/// standard deviation. `None` for fewer than two values or no spread.
pub fn scott_width(values: &[f64]) -> Option<f64> {
    let n = values.len();
    if n < 2 {
        return None;
    }
    let mean = values.iter().sum::<f64>() / n as f64;
    let var = values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (n - 1) as f64;
    let width = 3.49 * var.sqrt() / (n as f64).cbrt();
    (width.is_finite() && width > 0.0).then_some(width)
}

fn number(v: f64) -> String {
    // Edges such as 0.30000000000000004 are written as 0.3.
    let rounded = (v * 1e9).round() / 1e9;
    crate::format::general(if rounded.is_finite() { rounded } else { v })
}

/// The bins of `values` (missing values left out): the regular bins from
/// the lowest value (or the underflow limit) to the highest (or the
/// overflow limit), with a bin of their own for what is below and above.
pub fn bins(values: &[f64], binning: &Binning) -> Vec<Bin> {
    let data: Vec<f64> = values
        .iter()
        .copied()
        .filter(|v| v.is_finite())
        .take(MAX_EX_POINTS)
        .collect();
    if data.is_empty() {
        return Vec::new();
    }
    let left = binning.closed_left;
    let under = |v: f64| match binning.underflow {
        Some(u) => (left && v < u) || (!left && v <= u),
        None => false,
    };
    let over = |v: f64| match binning.overflow {
        Some(o) => (left && v >= o) || (!left && v > o),
        None => false,
    };
    let inner: Vec<f64> = data
        .iter()
        .copied()
        .filter(|&v| !under(v) && !over(v))
        .collect();
    let mut out = Vec::new();
    let (mut under_count, mut over_count) = (0usize, 0usize);
    for &v in &data {
        if under(v) {
            under_count += 1;
        } else if over(v) {
            over_count += 1;
        }
    }
    if let Some(u) = binning.underflow {
        out.push(Bin {
            lo: f64::NEG_INFINITY,
            hi: u,
            count: under_count,
            kind: BinKind::Underflow,
            label: format!("{} {}", if left { "<" } else { "≤" }, number(u)),
        });
    }
    if !inner.is_empty() {
        let start = binning
            .underflow
            .filter(|u| inner.iter().all(|v| *v >= *u))
            .unwrap_or_else(|| inner.iter().copied().fold(f64::INFINITY, f64::min));
        let end = binning
            .overflow
            .filter(|o| inner.iter().all(|v| *v <= *o))
            .unwrap_or_else(|| inner.iter().copied().fold(f64::NEG_INFINITY, f64::max));
        let span = end - start;
        let mut width = binning
            .size
            .filter(|w| w.is_finite() && *w > 0.0)
            .or_else(|| {
                binning
                    .count
                    .filter(|c| *c > 0)
                    .map(|c| span / c.min(MAX_BINS) as f64)
            })
            .or_else(|| scott_width(&inner))
            .unwrap_or(1.0);
        if span <= 0.0 {
            // All values equal: one bin around them.
            width = if width > 0.0 { width } else { 1.0 };
        }
        let mut n = if span > 0.0 {
            ((span / width) - 1e-9).ceil().max(1.0) as usize
        } else {
            1
        };
        if n > MAX_BINS {
            n = MAX_BINS;
            width = span / n as f64;
        }
        let edges: Vec<f64> = (0..=n).map(|k| start + width * k as f64).collect();
        let mut counts = vec![0usize; n];
        for &v in &inner {
            let k = if left {
                edges.partition_point(|e| *e <= v).saturating_sub(1)
            } else {
                edges.partition_point(|e| *e < v).saturating_sub(1)
            };
            counts[k.min(n - 1)] += 1;
        }
        for (k, count) in counts.into_iter().enumerate() {
            let (lo, hi) = (edges[k], edges[k + 1]);
            let (open, close) = if left {
                ("[", if k + 1 == n { "]" } else { ")" })
            } else {
                (if k == 0 { "[" } else { "(" }, "]")
            };
            out.push(Bin {
                lo,
                hi,
                count,
                kind: BinKind::Regular,
                label: format!("{open}{}, {}{close}", number(lo), number(hi)),
            });
        }
    }
    if let Some(o) = binning.overflow {
        out.push(Bin {
            lo: o,
            hi: f64::INFINITY,
            count: over_count,
            kind: BinKind::Overflow,
            label: format!("{} {}", if left { "≥" } else { ">" }, number(o)),
        });
    }
    out
}

/// Values added up by category, in the order the categories first appear.
/// Points without a category are each their own.
pub fn aggregate(series: &ExSeries) -> Vec<(String, f64)> {
    let mut out: Vec<(String, f64)> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for (row, &v) in series.values.iter().enumerate().take(MAX_EX_POINTS) {
        let v = if v.is_finite() { v } else { 0.0 };
        match series.category(row) {
            Some(name) => match at.get(name) {
                Some(&k) => out[k].1 += v,
                None => {
                    at.insert(name.to_owned(), out.len());
                    out.push((name.to_owned(), v));
                }
            },
            None => out.push(((row + 1).to_string(), v)),
        }
        if out.len() >= MAX_EX_POINTS {
            break;
        }
    }
    out
}

/// The columns of a Pareto chart: highest first, and the share of the sum
/// of the values that has been reached by each (0 to 1).
pub fn pareto(items: &[(String, f64)]) -> (Vec<(String, f64)>, Vec<f64>) {
    let mut sorted = items.to_vec();
    sorted.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let total: f64 = sorted.iter().map(|(_, v)| v.max(0.0)).sum();
    let mut running = 0.0;
    let shares = sorted
        .iter()
        .map(|(_, v)| {
            running += v.max(0.0);
            if total > 0.0 { running / total } else { 0.0 }
        })
        .collect();
    (sorted, shares)
}

// ---------------------------------------------------------------------
// Box and whisker

#[derive(Clone, Debug, PartialEq)]
pub struct BoxStats {
    pub min: f64,
    pub max: f64,
    pub q1: f64,
    pub median: f64,
    pub q3: f64,
    pub mean: f64,
    /// The lowest and highest value inside the fences (1.5 box lengths
    /// from the box).
    pub whisker_lo: f64,
    pub whisker_hi: f64,
    /// Values outside the fences.
    pub outliers: Vec<f64>,
    pub count: usize,
}

/// The value at share `p` of the sorted `data`, as `QUARTILE.EXC`
/// (`inclusive` false: position `p * (n + 1)`) or `QUARTILE.INC`
/// (`p * (n - 1) + 1`) find it, counted from 1 and interpolated; outside
/// the data it is the nearest end.
pub fn quantile(sorted: &[f64], p: f64, inclusive: bool) -> f64 {
    let n = sorted.len();
    if n == 0 {
        return f64::NAN;
    }
    let pos = if inclusive {
        p * (n as f64 - 1.0) + 1.0
    } else {
        p * (n as f64 + 1.0)
    };
    if pos <= 1.0 {
        return sorted[0];
    }
    if pos >= n as f64 {
        return sorted[n - 1];
    }
    let k = pos.floor() as usize;
    let frac = pos - k as f64;
    sorted[k - 1] + (sorted[k] - sorted[k - 1]) * frac
}

/// What a box chart draws for `values` (missing ones left out).
pub fn box_stats(values: &[f64], inclusive: bool) -> Option<BoxStats> {
    let mut data: Vec<f64> = values
        .iter()
        .copied()
        .filter(|v| v.is_finite())
        .take(MAX_EX_POINTS)
        .collect();
    if data.is_empty() {
        return None;
    }
    data.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let q1 = quantile(&data, 0.25, inclusive);
    let median = quantile(&data, 0.5, inclusive);
    let q3 = quantile(&data, 0.75, inclusive);
    let (low_fence, high_fence) = (q1 - 1.5 * (q3 - q1), q3 + 1.5 * (q3 - q1));
    let inside = data
        .iter()
        .filter(|v| **v >= low_fence && **v <= high_fence);
    let whisker_lo = inside.clone().copied().next().unwrap_or(q1);
    let whisker_hi = inside.copied().last().unwrap_or(q3);
    Some(BoxStats {
        min: data[0],
        max: data[data.len() - 1],
        q1,
        median,
        q3,
        mean: data.iter().sum::<f64>() / data.len() as f64,
        whisker_lo,
        whisker_hi,
        outliers: data
            .iter()
            .copied()
            .filter(|v| *v < low_fence || *v > high_fence)
            .collect(),
        count: data.len(),
    })
}

/// The groups of a box chart: the names of the categories in the order
/// they appear, and for each the values of every series. A chart with no
/// categories has one group with no name.
pub fn box_groups(series: &[ExSeries]) -> (Vec<String>, Vec<Vec<Vec<f64>>>) {
    let mut names: Vec<String> = Vec::new();
    for s in series {
        for row in 0..s.values.len().min(MAX_EX_POINTS) {
            if let Some(name) = s.category(row)
                && !names.iter().any(|n| n == name)
                && names.len() < MAX_GROUPS
            {
                names.push(name.to_owned());
            }
        }
    }
    if names.is_empty() {
        names.push(String::new());
    }
    let groups = series
        .iter()
        .map(|s| {
            let mut per: Vec<Vec<f64>> = vec![Vec::new(); names.len()];
            for (row, &v) in s.values.iter().enumerate().take(MAX_EX_POINTS) {
                let slot = match s.category(row) {
                    Some(name) => names.iter().position(|n| n == name),
                    None => Some(0),
                };
                if let Some(slot) = slot {
                    per[slot].push(v);
                }
            }
            per
        })
        .collect();
    (names, groups)
}

// ---------------------------------------------------------------------
// Trees: treemap and sunburst

/// A node of the hierarchy a treemap or sunburst shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub label: String,
    /// The sum of the leaves below, or the leaf's own value.
    pub value: f64,
    pub children: Vec<Node>,
}

/// The hierarchy of a series: the upper levels name a group once, on the
/// first row of it, and the rows below belong to it until the next name.
/// Only positive values are shown. The tree has the levels of the series as
/// its depth (at most [`MAX_EX_LEVELS`]).
pub fn tree(series: &ExSeries) -> Vec<Node> {
    let levels = series.levels.len().clamp(1, MAX_EX_LEVELS);
    // The top level of the clamp is the last one kept.
    let rows = series.values.len().min(MAX_EX_POINTS);
    let mut roots: Vec<Node> = Vec::new();
    let mut carried: Vec<String> = vec![String::new(); levels];
    let mut nodes = 0usize;
    for row in 0..rows {
        for (level, slot) in carried.iter_mut().enumerate().skip(1) {
            if let Some(Some(name)) = series.levels.get(level).and_then(|l| l.get(row)) {
                slot.clone_from(name);
            }
        }
        let v = series.values[row];
        if !(v.is_finite() && v > 0.0) {
            continue;
        }
        let leaf = series
            .levels
            .first()
            .and_then(|l| l.get(row))
            .and_then(|t| t.clone())
            .unwrap_or_default();
        // Path from the top level down to the leaf.
        let mut path: Vec<String> = (1..levels).rev().map(|k| carried[k].clone()).collect();
        path.push(leaf);
        let mut here = &mut roots;
        for (depth, label) in path.iter().enumerate() {
            let last = depth + 1 == path.len();
            // Rows of one name join, except a leaf: each row is one.
            let found = if last {
                None
            } else {
                here.iter().position(|n| n.label == *label)
            };
            let at = match found {
                Some(at) => at,
                None => {
                    if nodes >= MAX_NODES {
                        break;
                    }
                    nodes += 1;
                    here.push(Node {
                        label: label.clone(),
                        value: 0.0,
                        children: Vec::new(),
                    });
                    here.len() - 1
                }
            };
            here[at].value += v;
            here = &mut here[at].children;
        }
    }
    roots
}

/// A rectangle: left, top, width, height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tile {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Squarified treemap (Bruls, Huizing, van Wijk): rectangles for
/// `weights` (positive, highest first for the best result) that together
/// fill `frame`, each of an area in proportion to its weight. The result
/// is in the order of `weights`.
pub fn squarify(weights: &[f64], frame: Tile) -> Vec<Tile> {
    let n = weights.len();
    let total: f64 = weights.iter().map(|w| w.max(0.0)).sum();
    if n == 0
        || total.is_nan()
        || total <= 0.0
        || frame.w.is_nan()
        || frame.h.is_nan()
        || frame.w <= 0.0
        || frame.h <= 0.0
    {
        return vec![
            Tile {
                x: frame.x,
                y: frame.y,
                w: 0.0,
                h: 0.0
            };
            n
        ];
    }
    let scale = frame.w * frame.h / total;
    let areas: Vec<f64> = weights.iter().map(|w| w.max(0.0) * scale).collect();
    let mut out = vec![
        Tile {
            x: frame.x,
            y: frame.y,
            w: 0.0,
            h: 0.0
        };
        n
    ];
    let mut rest = frame;
    let mut i = 0;
    while i < n {
        let short = rest.w.min(rest.h);
        if short <= 0.0 {
            break;
        }
        // The worst aspect ratio of a row of areas laid along `short`.
        let worst = |row: &[f64]| {
            let sum: f64 = row.iter().sum();
            if sum <= 0.0 {
                return f64::INFINITY;
            }
            let (max, min) = row
                .iter()
                .fold((0.0f64, f64::INFINITY), |(a, b), &x| (a.max(x), b.min(x)));
            let s2 = short * short;
            ((s2 * max) / (sum * sum)).max((sum * sum) / (s2 * min.max(1e-12)))
        };
        let mut end = i + 1;
        while end < n && worst(&areas[i..=end]) <= worst(&areas[i..end]) {
            end += 1;
        }
        let row = &areas[i..end];
        let sum: f64 = row.iter().sum();
        let last_row = end >= n;
        if rest.w >= rest.h {
            // A column on the left, as wide as the row needs.
            let width = if last_row { rest.w } else { sum / rest.h };
            let mut y = rest.y;
            for (k, a) in row.iter().enumerate() {
                let h = if sum > 0.0 { rest.h * a / sum } else { 0.0 };
                out[i + k] = Tile {
                    x: rest.x,
                    y,
                    w: width,
                    h,
                };
                y += h;
            }
            rest = Tile {
                x: rest.x + width,
                y: rest.y,
                w: (rest.w - width).max(0.0),
                h: rest.h,
            };
        } else {
            let height = if last_row { rest.h } else { sum / rest.w };
            let mut x = rest.x;
            for (k, a) in row.iter().enumerate() {
                let w = if sum > 0.0 { rest.w * a / sum } else { 0.0 };
                out[i + k] = Tile {
                    x,
                    y: rest.y,
                    w,
                    h: height,
                };
                x += w;
            }
            rest = Tile {
                x: rest.x,
                y: rest.y + height,
                w: rest.w,
                h: (rest.h - height).max(0.0),
            };
        }
        i = end;
    }
    out
}

/// A tile of a treemap with what it shows.
#[derive(Clone, Debug, PartialEq)]
pub struct TreeTile {
    pub tile: Tile,
    pub depth: usize,
    pub label: String,
    pub value: f64,
    /// Which of the top level's nodes it is in (for the colour).
    pub top: usize,
    pub leaf: bool,
}

/// The tiles of a treemap in `frame`: nodes largest first, a node with
/// children is a tile too (drawn first, its children inside it below a
/// header of `header` units when there is room for one).
pub fn treemap(roots: &[Node], frame: Tile, header: f64) -> Vec<TreeTile> {
    let mut out = Vec::new();
    place(roots, frame, header, 0, None, &mut out);
    out
}

fn place(
    nodes: &[Node],
    frame: Tile,
    header: f64,
    depth: usize,
    top: Option<usize>,
    out: &mut Vec<TreeTile>,
) {
    if depth >= MAX_EX_LEVELS || out.len() >= MAX_NODES {
        return;
    }
    let mut order: Vec<usize> = (0..nodes.len()).collect();
    order.sort_by(|&a, &b| {
        nodes[b]
            .value
            .partial_cmp(&nodes[a].value)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let weights: Vec<f64> = order.iter().map(|&k| nodes[k].value).collect();
    let tiles = squarify(&weights, frame);
    for (slot, &k) in order.iter().enumerate() {
        let node = &nodes[k];
        let tile = tiles[slot];
        let top = top.unwrap_or(k);
        out.push(TreeTile {
            tile,
            depth,
            label: node.label.clone(),
            value: node.value,
            top,
            leaf: node.children.is_empty(),
        });
        if !node.children.is_empty() {
            let pad = 1.0;
            let mut inner = Tile {
                x: tile.x + pad,
                y: tile.y + pad,
                w: (tile.w - 2.0 * pad).max(0.0),
                h: (tile.h - 2.0 * pad).max(0.0),
            };
            if inner.h > header * 2.0 {
                inner.y += header;
                inner.h -= header;
            }
            place(&node.children, inner, header, depth + 1, Some(top), out);
        }
    }
}

/// One ring segment of a sunburst, in turns (0 to 1 round the circle,
/// from the top clockwise).
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub depth: usize,
    pub start: f64,
    pub sweep: f64,
    pub label: String,
    pub value: f64,
    pub top: usize,
    pub leaf: bool,
}

/// The segments of a sunburst: the top level's nodes share the circle in
/// proportion to their values, in the order of the data; the children of a
/// node share its segment.
pub fn sunburst(roots: &[Node]) -> Vec<Segment> {
    let mut out = Vec::new();
    spread(roots, 0.0, 1.0, 0, None, &mut out);
    out
}

fn spread(
    nodes: &[Node],
    start: f64,
    sweep: f64,
    depth: usize,
    top: Option<usize>,
    out: &mut Vec<Segment>,
) {
    if depth >= MAX_EX_LEVELS || out.len() >= MAX_NODES {
        return;
    }
    let total: f64 = nodes.iter().map(|n| n.value).sum();
    if total.is_nan() || total <= 0.0 {
        return;
    }
    let mut at = start;
    for (k, node) in nodes.iter().enumerate() {
        let share = sweep * node.value / total;
        let top = top.unwrap_or(k);
        out.push(Segment {
            depth,
            start: at,
            sweep: share,
            label: node.label.clone(),
            value: node.value,
            top,
            leaf: node.children.is_empty(),
        });
        spread(&node.children, at, share, depth + 1, Some(top), out);
        at += share;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cats(names: &[&str]) -> Vec<Option<String>> {
        names.iter().map(|n| Some((*n).to_owned())).collect()
    }

    #[test]
    fn a_waterfall_runs_from_step_to_step_and_totals_restart_it() {
        let steps = waterfall(&[100.0, -30.0, 20.0, 90.0, -10.0], &[3]);
        let ends: Vec<(f64, f64)> = steps.iter().map(|s| (s.from, s.to)).collect();
        assert_eq!(
            ends,
            vec![
                (0.0, 100.0),
                (100.0, 70.0),
                (70.0, 90.0),
                (0.0, 90.0),
                (90.0, 80.0)
            ]
        );
        assert_eq!(steps[1].kind, StepKind::Decrease);
        assert_eq!(steps[3].kind, StepKind::Total);
        assert_eq!(steps[2].kind, StepKind::Increase);
        // Missing values are steps of nothing.
        assert_eq!(waterfall(&[f64::NAN], &[])[0].to, 0.0);
    }

    #[test]
    fn bins_by_size_close_on_the_right_and_start_at_the_lowest_value() {
        let values = [1.0, 2.0, 2.0, 5.0, 6.0, 9.0];
        let b = bins(
            &values,
            &Binning {
                size: Some(4.0),
                ..Binning::default()
            },
        );
        // [1, 5] (5 is in), (5, 9]: 6 and 9.
        let counts: Vec<usize> = b.iter().map(|b| b.count).collect();
        assert_eq!(counts, vec![4, 2]);
        assert_eq!(b[0].label, "[1, 5]");
        assert_eq!(b[1].label, "(5, 9]");
    }

    #[test]
    fn bins_closed_on_the_left_take_the_edge_into_the_next_bin() {
        let values = [1.0, 2.0, 2.0, 5.0, 6.0, 9.0];
        let b = bins(
            &values,
            &Binning {
                size: Some(4.0),
                closed_left: true,
                ..Binning::default()
            },
        );
        let counts: Vec<usize> = b.iter().map(|b| b.count).collect();
        assert_eq!(counts, vec![3, 3]);
        assert_eq!(b[0].label, "[1, 5)");
        assert_eq!(b[1].label, "[5, 9]");
    }

    #[test]
    fn a_bin_count_divides_the_span_and_underflow_and_overflow_get_bins() {
        let values = [0.0, 1.0, 5.0, 10.0, 11.0, 30.0, 40.0];
        let b = bins(
            &values,
            &Binning {
                count: Some(2),
                underflow: Some(1.0),
                overflow: Some(30.0),
                ..Binning::default()
            },
        );
        assert_eq!(b.len(), 4);
        assert_eq!(b[0].kind, BinKind::Underflow);
        assert_eq!(b[0].label, "≤ 1");
        assert_eq!(b[0].count, 2);
        assert_eq!(b[3].kind, BinKind::Overflow);
        assert_eq!(b[3].label, "> 30");
        assert_eq!(b[3].count, 1);
        // Regular bins between 1 and 30: width 14.5.
        assert_eq!(b[1].count + b[2].count, 4);
        assert!((b[1].hi - 15.5).abs() < 1e-9);
    }

    #[test]
    fn automatic_bins_follow_scotts_rule() {
        let values: Vec<f64> = (1..=100).map(f64::from).collect();
        let w = scott_width(&values).unwrap();
        // s = 29.01, n^(1/3) = 4.64: 3.49 * 29.01 / 4.64 = 21.8.
        assert!((w - 21.8).abs() < 0.1, "{w}");
        let b = bins(&values, &Binning::default());
        assert_eq!(b.len(), 5);
        assert_eq!(b.iter().map(|b| b.count).sum::<usize>(), 100);
        // One value, equal values and nothing do not panic.
        assert_eq!(bins(&[3.0], &Binning::default()).len(), 1);
        assert_eq!(bins(&[3.0, 3.0, 3.0], &Binning::default())[0].count, 3);
        assert!(bins(&[f64::NAN], &Binning::default()).is_empty());
    }

    #[test]
    fn a_tiny_bin_width_is_cut_to_the_most_bins() {
        let b = bins(
            &[0.0, 1_000_000.0],
            &Binning {
                size: Some(0.001),
                ..Binning::default()
            },
        );
        assert_eq!(b.len(), MAX_BINS);
        assert_eq!(b.iter().map(|b| b.count).sum::<usize>(), 2);
    }

    #[test]
    fn a_pareto_sorts_and_accumulates() {
        let items = vec![
            ("a".to_owned(), 10.0),
            ("b".to_owned(), 60.0),
            ("c".to_owned(), 30.0),
        ];
        let (sorted, shares) = pareto(&items);
        assert_eq!(sorted[0].0, "b");
        assert_eq!(shares, vec![0.6, 0.9, 1.0]);
    }

    #[test]
    fn values_are_added_up_by_category() {
        let series = ExSeries {
            levels: vec![cats(&["x", "y", "x"])],
            values: vec![1.0, 2.0, 3.0],
            ..ExSeries::default()
        };
        assert_eq!(
            aggregate(&series),
            vec![("x".to_owned(), 4.0), ("y".to_owned(), 2.0)]
        );
    }

    #[test]
    fn quartiles_are_exclusive_or_inclusive_as_asked() {
        let data = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
        // Exclusive: positions 2.25, 4.5, 6.75.
        assert!((quantile(&data, 0.25, false) - 2.25).abs() < 1e-12);
        assert!((quantile(&data, 0.5, false) - 4.5).abs() < 1e-12);
        assert!((quantile(&data, 0.75, false) - 6.75).abs() < 1e-12);
        // Inclusive: positions 2.75, 4.5, 6.25.
        assert!((quantile(&data, 0.25, true) - 2.75).abs() < 1e-12);
        assert!((quantile(&data, 0.75, true) - 6.25).abs() < 1e-12);
        assert!(quantile(&[], 0.5, true).is_nan());
        assert_eq!(quantile(&[5.0], 0.25, false), 5.0);
    }

    #[test]
    fn a_box_has_whiskers_inside_the_fences_and_outliers_beyond() {
        let data = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 40.0];
        let b = box_stats(&data, true).unwrap();
        assert_eq!((b.q1, b.median, b.q3), (3.0, 5.0, 7.0));
        // Fences at -3 and 13: 40 is out.
        assert_eq!(b.outliers, vec![40.0]);
        assert_eq!((b.whisker_lo, b.whisker_hi), (1.0, 8.0));
        assert!((b.mean - 76.0 / 9.0).abs() < 1e-12);
        assert!(box_stats(&[], true).is_none());
    }

    #[test]
    fn box_groups_follow_the_categories() {
        let series = vec![ExSeries {
            levels: vec![cats(&["a", "b", "a", "b"])],
            values: vec![1.0, 10.0, 3.0, 20.0],
            ..ExSeries::default()
        }];
        let (names, groups) = box_groups(&series);
        assert_eq!(names, vec!["a", "b"]);
        assert_eq!(groups[0][0], vec![1.0, 3.0]);
        assert_eq!(groups[0][1], vec![10.0, 20.0]);
        let (names, _) = box_groups(&[ExSeries {
            values: vec![1.0],
            ..ExSeries::default()
        }]);
        assert_eq!(names, vec![String::new()]);
    }

    fn two_level() -> ExSeries {
        // Parents name their first row only.
        ExSeries {
            levels: vec![
                cats(&["a1", "a2", "b1", "b2", "b3"]),
                vec![Some("A".to_owned()), None, Some("B".to_owned()), None, None],
            ],
            values: vec![6.0, 2.0, 1.0, 1.0, 2.0],
            ..ExSeries::default()
        }
    }

    #[test]
    fn a_hierarchy_takes_its_groups_from_the_first_row_of_each() {
        let roots = tree(&two_level());
        assert_eq!(roots.len(), 2);
        assert_eq!((roots[0].label.as_str(), roots[0].value), ("A", 8.0));
        assert_eq!(roots[0].children.len(), 2);
        assert_eq!((roots[1].label.as_str(), roots[1].value), ("B", 4.0));
        assert_eq!(roots[1].children.len(), 3);
        // A flat series is a list of leaves; empty and negative rows go.
        let flat = ExSeries {
            levels: vec![cats(&["p", "q", "r"])],
            values: vec![1.0, -2.0, f64::NAN],
            ..ExSeries::default()
        };
        assert_eq!(tree(&flat).len(), 1);
    }

    fn overlap(a: &Tile, b: &Tile) -> f64 {
        let w = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
        let h = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
        if w > 1e-9 && h > 1e-9 { w * h } else { 0.0 }
    }

    #[test]
    fn squarified_tiles_fill_the_frame_without_overlap() {
        let frame = Tile {
            x: 10.0,
            y: 20.0,
            w: 300.0,
            h: 200.0,
        };
        let weights = [6.0, 6.0, 4.0, 3.0, 2.0, 2.0, 1.0];
        let tiles = squarify(&weights, frame);
        let total: f64 = weights.iter().sum();
        let mut area = 0.0;
        for (i, t) in tiles.iter().enumerate() {
            assert!(t.x >= frame.x - 1e-9 && t.x + t.w <= frame.x + frame.w + 1e-9);
            assert!(t.y >= frame.y - 1e-9 && t.y + t.h <= frame.y + frame.h + 1e-9);
            let want = frame.w * frame.h * weights[i] / total;
            assert!((t.w * t.h - want).abs() < 1e-6, "tile {i}");
            area += t.w * t.h;
            for u in &tiles[i + 1..] {
                assert_eq!(overlap(t, u), 0.0);
            }
        }
        assert!((area - frame.w * frame.h).abs() < 1e-6);
        // Nothing to place or no room.
        assert!(squarify(&[], frame).is_empty());
        assert_eq!(squarify(&[1.0], Tile { w: 0.0, ..frame })[0].w, 0.0);
    }

    #[test]
    fn a_treemap_puts_children_inside_their_parent() {
        let roots = tree(&two_level());
        let frame = Tile {
            x: 0.0,
            y: 0.0,
            w: 400.0,
            h: 300.0,
        };
        let tiles = treemap(&roots, frame, 16.0);
        let parents: Vec<&TreeTile> = tiles.iter().filter(|t| !t.leaf).collect();
        assert_eq!(parents.len(), 2);
        assert_eq!(parents[0].label, "A");
        let area = parents.iter().map(|t| t.tile.w * t.tile.h).sum::<f64>();
        assert!((area - 400.0 * 300.0).abs() < 1e-6);
        for leaf in tiles.iter().filter(|t| t.leaf) {
            let parent = parents.iter().find(|p| p.top == leaf.top).unwrap();
            assert!(leaf.tile.x >= parent.tile.x - 1e-9);
            assert!(leaf.tile.y >= parent.tile.y + 16.0 - 1e-9);
            assert!(leaf.tile.x + leaf.tile.w <= parent.tile.x + parent.tile.w + 1e-9);
            assert!(leaf.tile.y + leaf.tile.h <= parent.tile.y + parent.tile.h + 1e-9);
        }
        // Leaves do not overlap each other.
        let leaves: Vec<&TreeTile> = tiles.iter().filter(|t| t.leaf).collect();
        assert_eq!(leaves.len(), 5);
        for (i, a) in leaves.iter().enumerate() {
            for b in &leaves[i + 1..] {
                assert_eq!(overlap(&a.tile, &b.tile), 0.0);
            }
        }
    }

    #[test]
    fn sunburst_rings_share_a_full_turn() {
        let arcs = sunburst(&tree(&two_level()));
        for depth in 0..2 {
            let sum: f64 = arcs
                .iter()
                .filter(|a| a.depth == depth)
                .map(|a| a.sweep)
                .sum();
            assert!((sum - 1.0).abs() < 1e-12, "depth {depth}: {sum}");
        }
        assert_eq!(arcs[0].label, "A");
        assert!((arcs[0].sweep - 8.0 / 12.0).abs() < 1e-12);
        // A child lies inside its parent.
        let child = &arcs[1];
        assert!(child.start >= arcs[0].start);
        assert!(child.start + child.sweep <= arcs[0].start + arcs[0].sweep + 1e-12);
        assert!(sunburst(&[]).is_empty());
    }

    #[test]
    fn hostile_sizes_are_bounded() {
        let n = MAX_EX_POINTS * 2;
        let series = ExSeries {
            levels: vec![(0..n).map(|i| Some(i.to_string())).collect()],
            values: (0..n).map(|i| i as f64 + 1.0).collect(),
            ..ExSeries::default()
        };
        assert!(tree(&series).len() <= MAX_NODES);
        assert!(aggregate(&series).len() <= MAX_EX_POINTS);
        assert!(waterfall(&series.values, &[]).len() <= MAX_EX_POINTS);
    }
}
