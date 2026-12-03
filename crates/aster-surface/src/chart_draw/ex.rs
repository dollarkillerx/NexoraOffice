//! Charts of the newer kind: waterfall, funnel, histogram with its Pareto
//! line, box and whisker, treemap and sunburst.
//!
//! The numbers come from [`aster_sheets::chartex`]; this module only puts
//! them on the page, in the same visual language as the classic charts
//! (same text, gridlines, legend and colours).

use aster_sheets::Format;
use aster_sheets::chart::{DrawnChart, palette};
use aster_sheets::chartex::{
    self as cx, BinKind, ExChart, ExKind, ExSeries, MAX_EX_POINTS, StepKind, Tile,
};

use super::*;

/// Most bars, boxes, tiles and segments drawn.
const MAX_SHAPES: usize = 5_000;

fn dark_for(color: Rgba8) -> Rgba8 {
    if luminance(color) > 0.55 {
        [0x26, 0x26, 0x26, 0xff]
    } else {
        [0xff; 4]
    }
}

/// `color` mixed with white (`share` of white) or black (negative share).
fn mix(color: Rgba8, share: f64) -> Rgba8 {
    let to = if share >= 0.0 { 255.0 } else { 0.0 };
    let share = share.abs().clamp(0.0, 1.0);
    let c = |i: usize| (f64::from(color[i]) * (1.0 - share) + to * share).round() as u8;
    [c(0), c(1), c(2), color[3]]
}

fn format_of(code: Option<&str>) -> Format {
    code.map_or_else(Format::general, Format::parse)
}

/// The colour of point `row`: the part's colour for it, the series' own,
/// then `fallback`.
fn point_color(series: &ExSeries, row: usize, fallback: Rgba8) -> Rgba8 {
    series
        .point_fills
        .iter()
        .find(|(i, _)| *i == row)
        .map(|(_, c)| *c)
        .or(series.fill)
        .unwrap_or(fallback)
}

/// The legend: what the chart's colours mean.
pub(super) fn legend_entries(
    chart: &DrawnChart,
    ex: &ExChart,
    texts: &ChartTexts<'_>,
) -> Vec<Entry> {
    let color = |i: usize| palette(&chart.palette, i);
    let entry = |text: String, color: Rgba8| Entry {
        text,
        color,
        line: false,
    };
    let Some(first) = ex.series.first() else {
        return Vec::new();
    };
    match ex.kind {
        ExKind::Waterfall => vec![
            entry(texts.increase.to_owned(), first.fill.unwrap_or(color(0))),
            entry(texts.decrease.to_owned(), first.fill.unwrap_or(color(1))),
            entry(texts.total.to_owned(), first.fill.unwrap_or(color(2))),
        ],
        ExKind::BoxWhisker | ExKind::Histogram => ex
            .series
            .iter()
            .enumerate()
            .take(MAX_LEGEND)
            .map(|(i, s)| {
                entry(
                    s.name
                        .clone()
                        .unwrap_or_else(|| texts.series.replace("{n}", &(i + 1).to_string())),
                    s.fill.unwrap_or(color(i)),
                )
            })
            .collect(),
        ExKind::Funnel => (0..first.values.len().min(MAX_LEGEND))
            .map(|row| {
                entry(
                    first
                        .category(row)
                        .map_or_else(|| (row + 1).to_string(), str::to_owned),
                    point_color(first, row, color(0)),
                )
            })
            .collect(),
        ExKind::Treemap | ExKind::Sunburst => cx::tree(first)
            .iter()
            .enumerate()
            .take(MAX_LEGEND)
            .map(|(i, n)| entry(n.label.clone(), point_color(first, i, color(i))))
            .collect(),
    }
}

/// Draw the chart in `area` (below the title, beside the legend).
pub(super) fn draw(
    p: &mut Painter<'_>,
    chart: &DrawnChart,
    ex: &ExChart,
    area: Rect,
    style: &ChartStyle,
    colors: (Rgba8, Rgba8),
    _texts: &ChartTexts<'_>,
) {
    let Some(series) = ex.series.first() else {
        return;
    };
    let ctx = Ctx {
        chart,
        ex,
        style,
        text: colors.0,
        label: colors.1,
    };
    match ex.kind {
        ExKind::Waterfall => waterfall(p, &ctx, series, area),
        ExKind::Funnel => funnel(p, &ctx, series, area),
        ExKind::Histogram => histogram(p, &ctx, series, area),
        ExKind::BoxWhisker => boxes(p, &ctx, area),
        ExKind::Treemap => treemap(p, &ctx, series, area),
        ExKind::Sunburst => sunburst(p, &ctx, series, area),
    }
}

struct Ctx<'a> {
    chart: &'a DrawnChart,
    ex: &'a ExChart,
    style: &'a ChartStyle,
    text: Rgba8,
    label: Rgba8,
}

impl Ctx<'_> {
    fn color(&self, i: usize) -> Rgba8 {
        palette(&self.chart.palette, i)
    }
}

/// A scale of the data's extent that includes 0 and takes the part's
/// limits.
fn scale_for(ctx: &Ctx<'_>, lo: f64, hi: f64) -> Scale {
    let axis = DrawnAxis {
        kind: aster_sheets::chart::AxisKind::Value,
        side: aster_sheets::chart::AxisSide::Left,
        deleted: false,
        reversed: false,
        min: ctx.ex.value_axis.min,
        max: ctx.ex.value_axis.max,
        major_unit: ctx.ex.value_axis.major_unit,
        log: false,
        gridlines: true,
        title: None,
        format: Arc::new(Format::general()),
        labels: true,
    };
    nice_scale(lo.min(0.0), hi.max(0.0), Some(&axis), true)
}

/// The value axis on the left (and a percent axis on the right when
/// `right` is set), the category labels below. Returns the plot's
/// rectangle.
#[allow(clippy::too_many_arguments)]
fn axes(
    p: &mut Painter<'_>,
    ctx: &Ctx<'_>,
    area: Rect,
    scale: &Scale,
    value_format: &Format,
    labels: &[String],
    right: bool,
) -> Rect {
    let s = p.s();
    let size = 11.0;
    let axis = &ctx.ex.value_axis;
    let date = ctx.chart.date1904;
    let ticks: Vec<(f64, Arc<Paragraph>)> = if axis.deleted {
        Vec::new()
    } else {
        scale
            .ticks()
            .into_iter()
            .map(|v| {
                (
                    v,
                    p.text(&value_format.number(v, date), size, false, ctx.label),
                )
            })
            .collect()
    };
    let widest = ticks
        .iter()
        .map(|(_, t)| f64::from(t.width()))
        .fold(0.0, f64::max);
    let title = axis
        .title
        .as_deref()
        .filter(|t| !t.is_empty())
        .map(|t| p.text(t, size, false, ctx.text));
    let cat_title = ctx
        .ex
        .category_axis
        .title
        .as_deref()
        .filter(|t| !t.is_empty())
        .map(|t| p.text(t, size, false, ctx.text));
    let left_w = if ticks.is_empty() {
        0.0
    } else {
        widest + 8.0 * s
    } + title
        .as_ref()
        .map_or(0.0, |t| f64::from(t.height()) + 4.0 * s);
    let right_w = if right {
        f64::from(p.text("100%", size, false, ctx.label).width()) + 8.0 * s
    } else {
        0.0
    };
    let label_h = f64::from(p.text("0", size, false, ctx.label).height());
    let bottom_h = if ctx.ex.category_axis.deleted {
        0.0
    } else {
        label_h + 6.0 * s
    } + cat_title
        .as_ref()
        .map_or(0.0, |t| f64::from(t.height()) + 4.0 * s);
    let plot = Rect::new(
        area.x0 + left_w,
        area.y0 + 6.0 * s,
        (area.x1 - right_w - 4.0 * s).max(area.x0 + left_w + 10.0 * s),
        (area.y1 - bottom_h).max(area.y0 + 16.0 * s),
    );
    let y_of = |v: f64| plot.y1 - scale.share(v) * plot.height();
    for (v, t) in &ticks {
        let y = y_of(*v);
        if axis.gridlines {
            p.line((plot.x0, y), (plot.x1, y), ctx.style.grid, s.max(1.0));
        }
        p.put(
            t,
            plot.x0 - 6.0 * s - f64::from(t.width()),
            y - f64::from(t.height()) / 2.0,
        );
    }
    if right {
        for k in 0..=5 {
            let share = f64::from(k) / 5.0;
            let y = plot.y1 - share * plot.height();
            let t = p.text(&format!("{}%", k * 20), size, false, ctx.label);
            p.put(&t, plot.x1 + 6.0 * s, y - f64::from(t.height()) / 2.0);
        }
    }
    // The baseline at zero (or the bottom).
    let base = y_of(0.0).clamp(plot.y0, plot.y1);
    p.line((plot.x0, base), (plot.x1, base), ctx.style.grid, s.max(1.0));
    if let Some(t) = &title {
        p.put_rotated(
            t,
            area.x0 + f64::from(t.height()) / 2.0,
            (plot.y0 + plot.y1) / 2.0,
        );
    }
    if let Some(t) = &cat_title {
        p.put(
            t,
            (plot.x0 + plot.x1) / 2.0 - f64::from(t.width()) / 2.0,
            area.y1 - f64::from(t.height()),
        );
    }
    // Category labels, one under each slot; those that do not fit are
    // thinned out or cut.
    if !ctx.ex.category_axis.deleted && !labels.is_empty() {
        let slot = plot.width() / labels.len() as f64;
        let texts: Vec<Arc<Paragraph>> = labels
            .iter()
            .take(MAX_SHAPES)
            .map(|l| p.text(l, size, false, ctx.label))
            .collect();
        let widest = texts
            .iter()
            .map(|t| f64::from(t.width()))
            .fold(0.0, f64::max);
        let step = ((widest + 4.0 * s) / slot).ceil().max(1.0) as usize;
        let ty = plot.y1 + 4.0 * s;
        for (k, t) in texts.iter().enumerate().step_by(step) {
            let room = slot * step as f64;
            let center = plot.x0 + slot * (k as f64 + 0.5);
            let w = f64::from(t.width());
            p.ctx.push_clip_layer(
                &Rect::new(
                    center - room / 2.0,
                    ty,
                    center + room / 2.0,
                    ty + f64::from(t.height()) + 2.0,
                )
                .to_path(0.1),
            );
            p.put(t, center - w.min(room) / 2.0, ty);
            p.ctx.pop_layer();
        }
    }
    plot
}

/// The text of the categories of rows `0..n`.
fn category_texts(series: &ExSeries, n: usize) -> Vec<String> {
    (0..n.min(MAX_EX_POINTS))
        .map(|row| {
            series
                .category(row)
                .map_or_else(|| (row + 1).to_string(), str::to_owned)
        })
        .collect()
}

/// A label centred over `x`, its bottom at `y`.
fn label_above(p: &mut Painter<'_>, text: &str, x: f64, y: f64, color: Rgba8) {
    let t = p.text(text, 11.0, false, color);
    p.put(
        &t,
        x - f64::from(t.width()) / 2.0,
        y - f64::from(t.height()),
    );
}

fn waterfall(p: &mut Painter<'_>, ctx: &Ctx<'_>, series: &ExSeries, area: Rect) {
    let s = p.s();
    let steps = cx::waterfall(&series.values, &series.subtotals);
    if steps.is_empty() {
        return;
    }
    let (mut lo, mut hi) = (0.0f64, 0.0f64);
    for st in &steps {
        lo = lo.min(st.from).min(st.to);
        hi = hi.max(st.from).max(st.to);
    }
    let scale = scale_for(ctx, lo, hi);
    let format = format_of(
        ctx.ex
            .value_axis
            .format
            .as_deref()
            .or(series.value_format.as_deref()),
    );
    let labels = category_texts(series, steps.len());
    let plot = axes(p, ctx, area, &scale, &format, &labels, false);
    let y_of = |v: f64| plot.y1 - scale.share(v) * plot.height();
    let slot = plot.width() / steps.len() as f64;
    let bar_w = (slot / 1.5).max(1.0);
    let label_format = format_of(
        series
            .label_format
            .as_deref()
            .or(series.value_format.as_deref()),
    );
    let mut previous: Option<(f64, f64)> = None;
    for (k, st) in steps.iter().enumerate().take(MAX_SHAPES) {
        let center = plot.x0 + slot * (k as f64 + 0.5);
        let (x0, x1) = (center - bar_w / 2.0, center + bar_w / 2.0);
        let (ya, yb) = (y_of(st.from), y_of(st.to));
        let (top, bottom) = (ya.min(yb), ya.max(yb));
        let index = match st.kind {
            StepKind::Increase => 0,
            StepKind::Decrease => 1,
            StepKind::Total => 2,
        };
        let color = point_color(series, k, ctx.color(index));
        if series.connector_lines
            && let Some((px, py)) = previous
        {
            p.line(
                (px, py),
                (x0, py),
                ctx.style.grid.map(|c| c.saturating_sub(40)),
                s.max(1.0),
            );
        }
        p.fill(&Rect::new(x0, top, x1, bottom.max(top + s.max(1.0))), color);
        previous = Some((x1, yb));
        if series.labels.value {
            let v = if st.kind == StepKind::Total {
                st.to
            } else {
                st.to - st.from
            };
            let text = label_format.number(v, ctx.chart.date1904);
            label_above(p, &text, center, top - 2.0 * s, ctx.text);
        }
    }
}

fn funnel(p: &mut Painter<'_>, ctx: &Ctx<'_>, series: &ExSeries, area: Rect) {
    let s = p.s();
    let values: Vec<f64> = series
        .values
        .iter()
        .take(MAX_SHAPES)
        .map(|v| if v.is_finite() { v.max(0.0) } else { 0.0 })
        .collect();
    let max = values.iter().copied().fold(0.0, f64::max);
    if values.is_empty() || max <= 0.0 {
        return;
    }
    let labels = category_texts(series, values.len());
    let texts: Vec<Arc<Paragraph>> = labels
        .iter()
        .map(|l| p.text(l, 11.0, false, ctx.label))
        .collect();
    let label_w = texts
        .iter()
        .map(|t| f64::from(t.width()))
        .fold(0.0, f64::max)
        .min(area.width() / 3.0);
    let plot = Rect::new(
        area.x0 + label_w + 8.0 * s,
        area.y0 + 4.0 * s,
        area.x1 - 4.0 * s,
        area.y1 - 4.0 * s,
    );
    if plot.width() < 10.0 * s || plot.height() < 10.0 * s {
        return;
    }
    let slot = plot.height() / values.len() as f64;
    let bar_h = (slot / 1.06).max(1.0);
    let format = format_of(
        series
            .label_format
            .as_deref()
            .or(series.value_format.as_deref()),
    );
    let center = (plot.x0 + plot.x1) / 2.0;
    for (k, v) in values.iter().enumerate() {
        let width = plot.width() * v / max;
        let mid = plot.y0 + slot * (k as f64 + 0.5);
        let rect = Rect::new(
            center - width / 2.0,
            mid - bar_h / 2.0,
            center + width / 2.0,
            mid + bar_h / 2.0,
        );
        let color = point_color(series, k, ctx.color(0));
        p.fill(&rect, color);
        let t = &texts[k];
        p.ctx.push_clip_layer(
            &Rect::new(
                area.x0,
                mid - slot / 2.0,
                area.x0 + label_w + 4.0 * s,
                mid + slot / 2.0,
            )
            .to_path(0.1),
        );
        p.put(
            t,
            area.x0 + label_w - f64::from(t.width()).min(label_w),
            mid - f64::from(t.height()) / 2.0,
        );
        p.ctx.pop_layer();
        if series.labels.value || series.labels.category {
            let mut parts = Vec::new();
            if series.labels.category {
                parts.push(labels[k].clone());
            }
            if series.labels.value {
                parts.push(format.number(*v, ctx.chart.date1904));
            }
            let l = p.text(&parts.join(" "), 11.0, false, dark_for(color));
            if f64::from(l.width()) <= width.max(f64::from(l.width()) * 0.0) + 1.0
                || width > 20.0 * s
            {
                p.put(
                    &l,
                    center - f64::from(l.width()) / 2.0,
                    mid - f64::from(l.height()) / 2.0,
                );
            }
        }
    }
}

fn histogram(p: &mut Painter<'_>, ctx: &Ctx<'_>, series: &ExSeries, area: Rect) {
    let s = p.s();
    // Binned numbers, or numbers added up by category.
    let binned = series.binning.is_some() || series.levels.is_empty();
    let mut items: Vec<(String, f64)> = if binned {
        let binning = series.binning.unwrap_or_default();
        cx::bins(&series.values, &binning)
            .into_iter()
            .map(|b| (b.label, b.count as f64))
            .collect()
    } else {
        cx::aggregate(series)
    };
    if items.is_empty() {
        return;
    }
    let kinds: Vec<BinKind> = if binned {
        cx::bins(&series.values, &series.binning.unwrap_or_default())
            .iter()
            .map(|b| b.kind)
            .collect()
    } else {
        Vec::new()
    };
    let mut shares: Vec<f64> = Vec::new();
    if ctx.ex.pareto {
        let (sorted, cumulative) = cx::pareto(&items);
        items = sorted;
        shares = cumulative;
    }
    let hi = items.iter().map(|(_, v)| *v).fold(0.0, f64::max);
    let scale = scale_for(ctx, 0.0, hi);
    let format = format_of(ctx.ex.value_axis.format.as_deref());
    let labels: Vec<String> = items.iter().map(|(l, _)| l.clone()).collect();
    let plot = axes(p, ctx, area, &scale, &format, &labels, ctx.ex.pareto);
    let y_of = |v: f64| plot.y1 - scale.share(v) * plot.height();
    let slot = plot.width() / items.len() as f64;
    // Bins touch; columns by category have a gap.
    let gap = if binned && !ctx.ex.pareto { 0.0 } else { 0.5 };
    let bar_w = (slot / (1.0 + gap)).max(1.0);
    let base = y_of(0.0);
    let label_format = format_of(series.label_format.as_deref());
    for (k, (_, v)) in items.iter().enumerate().take(MAX_SHAPES) {
        let center = plot.x0 + slot * (k as f64 + 0.5);
        let rect = Rect::new(
            center - bar_w / 2.0,
            y_of(*v).min(base),
            center + bar_w / 2.0,
            base.max(y_of(*v)),
        );
        let mut color = point_color(series, k, ctx.color(0));
        if binned
            && !ctx.ex.pareto
            && matches!(kinds.get(k), Some(BinKind::Underflow | BinKind::Overflow))
            && series.fill.is_none()
        {
            color = mix(color, 0.35);
        }
        p.fill(&rect, color);
        if gap == 0.0 && slot > 3.0 * s {
            p.stroke(
                &rect.to_path(0.1),
                ctx.chart.plot_background.unwrap_or(ctx.style.background),
                s.max(1.0),
            );
        }
        if series.labels.value {
            label_above(
                p,
                &label_format.number(*v, ctx.chart.date1904),
                center,
                rect.y0 - 2.0 * s,
                ctx.text,
            );
        }
    }
    if ctx.ex.pareto {
        let line = ctx.color(1);
        let mut path = BezPath::new();
        let points: Vec<Point> = shares
            .iter()
            .enumerate()
            .map(|(k, share)| {
                Point::new(
                    plot.x0 + slot * (k as f64 + 0.5),
                    plot.y1 - share * plot.height(),
                )
            })
            .collect();
        for (k, pt) in points.iter().enumerate() {
            if k == 0 {
                path.move_to(*pt);
            } else {
                path.line_to(*pt);
            }
        }
        p.stroke(&path, line, 2.0 * s);
        for pt in points.iter().take(MAX_SHAPES) {
            p.fill(&Circle::new(*pt, 3.0 * s), line);
        }
    }
}

fn boxes(p: &mut Painter<'_>, ctx: &Ctx<'_>, area: Rect) {
    let s = p.s();
    let all = &ctx.ex.series;
    let (names, groups) = cx::box_groups(all);
    let stats: Vec<Vec<Option<cx::BoxStats>>> = all
        .iter()
        .zip(&groups)
        .map(|(series, per)| {
            per.iter()
                .map(|values| cx::box_stats(values, series.quartile_inclusive))
                .collect()
        })
        .collect();
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for (series, per) in all.iter().zip(&stats) {
        for st in per.iter().flatten() {
            let (a, b) = if series.outliers {
                (st.min, st.max)
            } else {
                (st.whisker_lo, st.whisker_hi)
            };
            lo = lo.min(a.min(st.mean));
            hi = hi.max(b.max(st.mean));
        }
    }
    if !lo.is_finite() {
        return;
    }
    // A box chart need not start at zero.
    let axis = DrawnAxis {
        kind: aster_sheets::chart::AxisKind::Value,
        side: aster_sheets::chart::AxisSide::Left,
        deleted: false,
        reversed: false,
        min: ctx.ex.value_axis.min,
        max: ctx.ex.value_axis.max,
        major_unit: ctx.ex.value_axis.major_unit,
        log: false,
        gridlines: true,
        title: None,
        format: Arc::new(Format::general()),
        labels: true,
    };
    let scale = nice_scale(lo, hi, Some(&axis), true);
    let format = format_of(
        ctx.ex
            .value_axis
            .format
            .as_deref()
            .or(all[0].value_format.as_deref()),
    );
    let labels: Vec<String> = if names.len() == 1 && names[0].is_empty() {
        Vec::new()
    } else {
        names.clone()
    };
    let plot = axes(p, ctx, area, &scale, &format, &labels, false);
    let y_of = |v: f64| plot.y1 - scale.share(v) * plot.height();
    let slot = plot.width() / names.len() as f64;
    let share = slot / (1.0 + 0.5);
    let each = share / all.len() as f64;
    for (si, (series, per)) in all.iter().zip(&stats).enumerate() {
        let color = series.fill.unwrap_or(ctx.color(si));
        let ink = if luminance(color) > 0.55 {
            mix(color, -0.55)
        } else {
            mix(color, -0.45)
        };
        let ink = if series.fill.is_some() {
            ink
        } else {
            mix(color, -0.5)
        };
        let mut mean_points: Vec<Point> = Vec::new();
        for (gi, st) in per.iter().enumerate() {
            let Some(st) = st else { continue };
            let center =
                plot.x0 + slot * (gi as f64 + 0.5) - share / 2.0 + each * (si as f64 + 0.5);
            let w = (each * 0.9).max(2.0);
            let (x0, x1) = (center - w / 2.0, center + w / 2.0);
            let (yq1, yq3) = (y_of(st.q1), y_of(st.q3));
            // Whiskers.
            p.line(
                (center, y_of(st.whisker_hi)),
                (center, yq3),
                ink,
                s.max(1.0),
            );
            p.line(
                (center, yq1),
                (center, y_of(st.whisker_lo)),
                ink,
                s.max(1.0),
            );
            let cap = w / 4.0;
            p.line(
                (center - cap, y_of(st.whisker_hi)),
                (center + cap, y_of(st.whisker_hi)),
                ink,
                s.max(1.0),
            );
            p.line(
                (center - cap, y_of(st.whisker_lo)),
                (center + cap, y_of(st.whisker_lo)),
                ink,
                s.max(1.0),
            );
            let rect = Rect::new(
                x0,
                yq3.min(yq1),
                x1,
                yq1.max(yq3).max(yq3.min(yq1) + s.max(1.0)),
            );
            p.fill(&rect, color);
            p.stroke(&rect.to_path(0.1), ink, s.max(1.0));
            p.line((x0, y_of(st.median)), (x1, y_of(st.median)), ink, 1.5 * s);
            if series.inner_points {
                for v in series_values(&groups[si][gi]) {
                    if v >= st.whisker_lo && v <= st.whisker_hi {
                        p.fill(&Circle::new((center, y_of(v)), 2.0 * s), ink);
                    }
                }
            }
            if series.outliers {
                for v in &st.outliers {
                    p.stroke(
                        &Circle::new((center, y_of(*v)), 3.0 * s).to_path(0.1),
                        ink,
                        s.max(1.0),
                    );
                }
            }
            let mean = Point::new(center, y_of(st.mean));
            if series.mean_marker {
                let r = 3.5 * s;
                p.line(
                    (mean.x - r, mean.y - r),
                    (mean.x + r, mean.y + r),
                    ink,
                    s.max(1.0),
                );
                p.line(
                    (mean.x - r, mean.y + r),
                    (mean.x + r, mean.y - r),
                    ink,
                    s.max(1.0),
                );
            }
            mean_points.push(mean);
        }
        if series.mean_line && mean_points.len() > 1 {
            let mut path = BezPath::new();
            for (k, pt) in mean_points.iter().enumerate() {
                if k == 0 {
                    path.move_to(*pt);
                } else {
                    path.line_to(*pt);
                }
            }
            p.stroke(&path, color, 1.5 * s);
        }
    }
}

fn series_values(values: &[f64]) -> impl Iterator<Item = f64> + '_ {
    values
        .iter()
        .copied()
        .filter(|v| v.is_finite())
        .take(MAX_SHAPES)
}

fn treemap(p: &mut Painter<'_>, ctx: &Ctx<'_>, series: &ExSeries, area: Rect) {
    let s = p.s();
    let roots = cx::tree(series);
    if roots.is_empty() {
        return;
    }
    let frame = Tile {
        x: area.x0 + 2.0 * s,
        y: area.y0 + 2.0 * s,
        w: (area.width() - 4.0 * s).max(1.0),
        h: (area.height() - 4.0 * s).max(1.0),
    };
    let header = 16.0 * s;
    let tiles = cx::treemap(&roots, frame, header);
    let format = format_of(
        series
            .label_format
            .as_deref()
            .or(series.value_format.as_deref()),
    );
    let two = series.levels.len() > 1;
    for t in tiles.iter().take(MAX_SHAPES) {
        let rect = Rect::new(t.tile.x, t.tile.y, t.tile.x + t.tile.w, t.tile.y + t.tile.h);
        if rect.width() < 1.0 || rect.height() < 1.0 {
            continue;
        }
        let base = point_color(series, t.top, ctx.color(t.top));
        let color = if t.leaf {
            if two {
                mix(base, 0.1 * t.depth as f64)
            } else {
                base
            }
        } else {
            mix(base, -0.2)
        };
        p.fill(&rect, color);
        p.stroke(&rect.to_path(0.1), ctx.style.background, s.max(1.0));
        let wants_value = series.labels.value;
        let text = if t.leaf && wants_value {
            format!("{} {}", t.label, format.number(t.value, ctx.chart.date1904))
        } else {
            t.label.clone()
        };
        if text.trim().is_empty() || rect.width() < 24.0 * s || rect.height() < 13.0 * s {
            continue;
        }
        let l = p.text(&text, 11.0, !t.leaf, dark_for(color));
        p.ctx.push_clip_layer(&rect.inset(-2.0 * s).to_path(0.1));
        p.put(&l, rect.x0 + 4.0 * s, rect.y0 + 2.0 * s);
        p.ctx.pop_layer();
    }
}

fn sunburst(p: &mut Painter<'_>, ctx: &Ctx<'_>, series: &ExSeries, area: Rect) {
    let s = p.s();
    let roots = cx::tree(series);
    let arcs = cx::sunburst(&roots);
    if arcs.is_empty() {
        return;
    }
    let depth = arcs.iter().map(|a| a.depth).max().unwrap_or(0) + 1;
    let radius = (area.width().min(area.height()) / 2.0 - 4.0 * s).max(4.0);
    let center = Point::new((area.x0 + area.x1) / 2.0, (area.y0 + area.y1) / 2.0);
    let ring = radius / depth as f64;
    let format = format_of(
        series
            .label_format
            .as_deref()
            .or(series.value_format.as_deref()),
    );
    for a in arcs.iter().take(MAX_SHAPES) {
        let (inner, outer) = (ring * a.depth as f64, ring * (a.depth + 1) as f64);
        let start = a.start * TAU - FRAC_PI_2;
        let sweep = (a.sweep * TAU).min(TAU - 1e-6);
        if sweep <= 1e-6 {
            continue;
        }
        let base = point_color(series, a.top, ctx.color(a.top));
        let color = mix(base, 0.16 * a.depth as f64);
        let shape = sector(center, outer, inner, start, sweep);
        p.fill(&shape, color);
        p.stroke(&shape, ctx.style.background, s.max(1.0));
        let text = if series.labels.value {
            format!("{} {}", a.label, format.number(a.value, ctx.chart.date1904))
        } else {
            a.label.clone()
        };
        if text.trim().is_empty() {
            continue;
        }
        let l = p.text(&text, 11.0, false, dark_for(color));
        let (lw, lh) = (f64::from(l.width()), f64::from(l.height()));
        let mid = start + sweep / 2.0;
        let r = (inner + outer) / 2.0;
        // The text goes in the middle of the segment, and only where all of
        // it is inside the segment (as Word does): no label spills over the
        // neighbours.
        let at = Point::new(center.x + r * mid.cos(), center.y + r * mid.sin());
        let text_box = Rect::new(
            at.x - lw / 2.0,
            at.y - lh / 2.0,
            at.x + lw / 2.0,
            at.y + lh / 2.0,
        );
        if label_fits(center, inner, outer, start, sweep, &text_box, 1.5 * s) {
            p.put(&l, text_box.x0, text_box.y0);
        }
    }
}

/// Whether `text` lies inside the ring segment from `inner` to `outer` (radii
/// from `center`) that starts at angle `start` and spans `sweep` (radians),
/// with `pad` to spare: its corners and the middles of its sides are tested.
fn label_fits(
    center: Point,
    inner: f64,
    outer: f64,
    start: f64,
    sweep: f64,
    text: &Rect,
    pad: f64,
) -> bool {
    let (mx, my) = ((text.x0 + text.x1) / 2.0, (text.y0 + text.y1) / 2.0);
    let points = [
        (text.x0, text.y0),
        (text.x1, text.y0),
        (text.x1, text.y1),
        (text.x0, text.y1),
        (mx, text.y0),
        (mx, text.y1),
        (text.x0, my),
        (text.x1, my),
    ];
    points.iter().all(|&(x, y)| {
        let (dx, dy) = (x - center.x, y - center.y);
        let radius = dx.hypot(dy);
        let inside_radius = (inner <= 0.0 || radius >= inner + pad) && radius <= outer - pad;
        if !inside_radius {
            return false;
        }
        if sweep >= TAU - 1e-3 {
            return true;
        }
        // The angle past the segment's start, with the room the pad takes at
        // this radius.
        let angle = (dy.atan2(dx) - start).rem_euclid(TAU);
        let margin = pad / radius.max(pad);
        angle >= margin && angle <= sweep - margin
    })
}

#[cfg(test)]
#[allow(clippy::chunks_exact_to_as_chunks)]
mod tests {
    use aster_sheets::chart::{Chart, LegendPos};
    use aster_sheets::chartex::{Binning, ExSeries};

    use super::*;

    const WORDS: ChartTexts<'static> = ChartTexts {
        series: "Series {n}",
        title: "Chart Title",
        not_shown: "Part of this chart is not shown",
        increase: "Increase",
        decrease: "Decrease",
        total: "Total",
    };

    const RED: [u8; 4] = [0xe0, 0x20, 0x20, 0xff];
    const BLUE: [u8; 4] = [0x20, 0x40, 0xe0, 0xff];
    const GREEN: [u8; 4] = [0x20, 0xb0, 0x40, 0xff];

    fn cats(names: &[&str]) -> Vec<Option<String>> {
        names.iter().map(|n| Some((*n).to_owned())).collect()
    }

    fn render(ex: ExChart, title: Option<&str>, legend: Option<LegendPos>) -> (Vec<u8>, usize) {
        let chart = Chart {
            title: title.map(str::to_owned),
            legend,
            palette: vec![RED, BLUE, GREEN, [0xa0, 0x20, 0xa0, 0xff]],
            ex: Some(Arc::new(ex)),
            ..Chart::default()
        };
        let drawn = aster_sheets::Workbook::default().resolve_chart(&chart);
        let mut shaper = Shaper::new();
        let mut resources = Resources::default();
        let style = ChartStyle {
            background: [0xff; 4],
            text: [0x26, 0x26, 0x26, 0xff],
            label: [0x59, 0x59, 0x59, 0xff],
            grid: [0xd9, 0xd9, 0xd9, 0xff],
        };
        let pixmap = render_chart(
            &mut shaper,
            &mut resources,
            &drawn,
            (480, 320),
            1.0,
            &style,
            &WORDS,
        );
        let data = pixmap.data_as_u8_slice().to_vec();
        if let Ok(dir) = std::env::var("ASTER_DUMP_DIR") {
            use std::sync::atomic::{AtomicUsize, Ordering};
            static COUNT: AtomicUsize = AtomicUsize::new(0);
            let n = COUNT.fetch_add(1, Ordering::Relaxed);
            let mut out = Vec::new();
            let mut enc = png::Encoder::new(&mut out, 480, 320);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header().unwrap().write_image_data(&data).unwrap();
            std::fs::write(format!("{dir}/chartex-{n}.png"), out).unwrap();
        }
        (data, 480)
    }

    fn near(shot: &(Vec<u8>, usize), color: [u8; 4]) -> usize {
        shot.0
            .chunks_exact(4)
            .filter(|p| (0..3).all(|i| p[i].abs_diff(color[i]) < 24))
            .count()
    }

    fn series(cats_: &[&str], values: &[f64]) -> ExSeries {
        ExSeries {
            name: Some("S".to_owned()),
            levels: vec![cats(cats_)],
            values: values.to_vec(),
            labels: cx::ExLabels {
                value: true,
                ..cx::ExLabels::default()
            },
            ..ExSeries::default()
        }
    }

    fn chart_of(kind: ExKind, s: ExSeries) -> ExChart {
        let mut ex = ExChart::new(kind);
        ex.series.push(s);
        ex
    }

    #[test]
    fn a_waterfall_draws_increase_decrease_and_total_in_their_colours() {
        let mut s = series(
            &["Start", "Up", "Down", "End"],
            &[100.0, 50.0, -30.0, 120.0],
        );
        s.subtotals = vec![0, 3];
        let shot = render(
            chart_of(ExKind::Waterfall, s),
            Some("Cash"),
            Some(LegendPos::Bottom),
        );
        // Palette 0 for increases, 1 for decreases, 2 for totals: the first
        // appears in the legend and the one bar, and so on.
        assert!(near(&shot, RED) > 200, "increase");
        assert!(near(&shot, BLUE) > 200, "decrease");
        assert!(near(&shot, GREEN) > 500, "totals");
    }

    #[test]
    fn a_funnel_gets_narrower_down_the_list() {
        let s = series(&["Visits", "Sign-ups", "Buyers"], &[100.0, 50.0, 10.0]);
        let shot = render(chart_of(ExKind::Funnel, s), None, None);
        // The default colour of the funnel is the first of the palette.
        assert!(near(&shot, RED) > 1000);
        let rows: Vec<usize> = (0..320)
            .map(|y| {
                shot.0[(y * 480) * 4..][..480 * 4]
                    .chunks_exact(4)
                    .filter(|p| (0..3).all(|i| p[i].abs_diff(RED[i]) < 24))
                    .count()
            })
            .collect();
        let widest = |from: usize, to: usize| rows[from..to].iter().copied().max().unwrap_or(0);
        assert!(widest(0, 107) > widest(107, 214));
        assert!(widest(107, 214) > widest(214, 320));
    }

    #[test]
    fn a_histogram_draws_touching_columns_and_a_pareto_line_on_top() {
        let mut s = series(&[], &[1.0, 2.0, 2.0, 3.0, 3.0, 3.0, 4.0, 4.0, 5.0, 9.0]);
        s.levels.clear();
        s.binning = Some(Binning {
            count: Some(4),
            ..Binning::default()
        });
        let plain = render(chart_of(ExKind::Histogram, s.clone()), None, None);
        assert!(near(&plain, RED) > 1500);
        let mut ex = chart_of(ExKind::Histogram, s);
        ex.pareto = true;
        let with = render(ex, None, None);
        // The Pareto line is the second colour.
        assert!(near(&with, BLUE) > 50);
    }

    #[test]
    fn a_pareto_over_categories_sorts_the_columns() {
        let s = series(&["a", "b", "c", "a"], &[1.0, 8.0, 3.0, 1.0]);
        let mut ex = chart_of(ExKind::Histogram, s);
        ex.pareto = true;
        let shot = render(ex, None, None);
        assert!(near(&shot, RED) > 1500);
        assert!(near(&shot, BLUE) > 30);
    }

    #[test]
    fn a_box_chart_draws_boxes_in_the_series_colour() {
        let s = ExSeries {
            name: Some("S".to_owned()),
            levels: vec![cats(&["a"; 9])],
            values: vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 40.0],
            ..ExSeries::default()
        };
        let shot = render(chart_of(ExKind::BoxWhisker, s), None, None);
        assert!(near(&shot, RED) > 800);
    }

    #[test]
    fn a_treemap_fills_its_frame_with_the_groups_colours() {
        let s = ExSeries {
            levels: vec![
                cats(&["a1", "a2", "b1", "b2"]),
                vec![Some("A".to_owned()), None, Some("B".to_owned()), None],
            ],
            values: vec![4.0, 2.0, 3.0, 3.0],
            ..ExSeries::default()
        };
        let shot = render(chart_of(ExKind::Treemap, s), None, None);
        let covered = near(&shot, RED) + near(&shot, BLUE);
        // The frame is 480x320 less the border: nearly all of it.
        assert!(covered > 480 * 320 / 3, "{covered}");
        assert!(near(&shot, RED) > 20_000 && near(&shot, BLUE) > 20_000);
    }

    #[test]
    fn a_sunburst_draws_rings_in_a_round_shape() {
        let s = ExSeries {
            levels: vec![
                cats(&["a1", "a2", "b1"]),
                vec![Some("A".to_owned()), None, Some("B".to_owned())],
            ],
            values: vec![2.0, 2.0, 4.0],
            ..ExSeries::default()
        };
        let shot = render(chart_of(ExKind::Sunburst, s), None, None);
        let (r, b) = (near(&shot, RED), near(&shot, BLUE));
        // Disc of about radius 150: 70 000 pixels, in the two groups' hues
        // (lighter at the outer ring, so only part is near the plain one).
        assert!(r > 3_000 && b > 3_000, "{r} {b}");
        // The corners are background.
        let corner = (20 * 480 + 20) * 4;
        assert_eq!(&shot.0[corner..corner + 4], &[0xff; 4]);
    }

    #[test]
    fn a_label_is_only_drawn_where_all_of_it_is_inside_its_segment() {
        let center = Point::new(100.0, 100.0);
        // A wide segment of the outer ring (a quarter of it, 20 to 80 out)
        // takes a small label at its middle.
        let mid = -FRAC_PI_2 + FRAC_PI_2 / 2.0;
        let at = Point::new(100.0 + 50.0 * mid.cos(), 100.0 + 50.0 * mid.sin());
        let small = Rect::new(at.x - 10.0, at.y - 4.0, at.x + 10.0, at.y + 4.0);
        assert!(label_fits(
            center, 20.0, 80.0, -FRAC_PI_2, FRAC_PI_2, &small, 1.0
        ));
        // The same label is too wide for a thin wedge of the inner ring.
        let thin = 0.2;
        let mid = -FRAC_PI_2 + thin / 2.0;
        let at = Point::new(100.0 + 30.0 * mid.cos(), 100.0 + 30.0 * mid.sin());
        let wide = Rect::new(at.x - 25.0, at.y - 4.0, at.x + 25.0, at.y + 4.0);
        assert!(!label_fits(
            center, 10.0, 50.0, -FRAC_PI_2, thin, &wide, 1.0
        ));
        // A label wider than the ring is thick does not fit at the side.
        let at = Point::new(130.0, 100.0);
        let across = Rect::new(at.x - 20.0, at.y - 4.0, at.x + 20.0, at.y + 4.0);
        assert!(!label_fits(center, 20.0, 40.0, -0.5, 1.0, &across, 1.0));
        // A whole disc takes what is inside it.
        let inside = Rect::new(90.0, 95.0, 110.0, 105.0);
        assert!(label_fits(center, 0.0, 50.0, 0.0, TAU, &inside, 1.0));
    }

    #[test]
    fn empty_and_hostile_charts_draw_a_frame_and_stay_quick() {
        for kind in [
            ExKind::Waterfall,
            ExKind::Funnel,
            ExKind::Histogram,
            ExKind::BoxWhisker,
            ExKind::Treemap,
            ExKind::Sunburst,
        ] {
            let _ = render(
                chart_of(kind, ExSeries::default()),
                Some(""),
                Some(LegendPos::Right),
            );
            let nan = series(&["x"], &[f64::NAN]);
            let _ = render(chart_of(kind, nan), None, None);
            let n = MAX_EX_POINTS;
            let big = ExSeries {
                levels: vec![(0..n).map(|i| Some(format!("c{i}"))).collect()],
                values: (0..n).map(|i| (i % 97) as f64 + 1.0).collect(),
                ..ExSeries::default()
            };
            let started = std::time::Instant::now();
            let _ = render(chart_of(kind, big), None, None);
            assert!(started.elapsed().as_secs() < 20, "{kind:?}");
        }
    }
}
