//! Chart parts of the newer kind (`…/chartEx1.xml`, root `cx:chartSpace`,
//! Office 2016): waterfall, funnel, histogram (with its Pareto line), box
//! and whisker, treemap and sunburst.
//!
//! The values come from the cached points of the part (`cx:data` with
//! `cx:strDim` and `cx:numDim`); the workbook ranges they name are kept so
//! a workbook can show its cells' current values. Title, legend, axes,
//! data labels and colours are read where the part states them. Any other
//! kind (`regionMap`, and what Office adds later) gives a chart that names
//! the kind in `not_shown` and has nothing to plot, so the callers keep
//! their placeholder.
//!
//! Everything is bounded like the classic chart reader: parts over
//! [`crate::chart::MAX_PART`] bytes are not read; points, levels, series
//! and text are cut.

use std::sync::Arc;

use aster_sheets::Rgba;
use aster_sheets::chart::{Chart, LegendPos, MAX_TEXT};
use aster_sheets::chartex::{
    Binning, ExAxis, ExChart, ExKind, ExLabels, ExSeries, MAX_EX_LEVELS, MAX_EX_POINTS,
    MAX_EX_SERIES,
};

use crate::drawingml::{ColorContext, ColorMap, ColorSpec, FillSpec, Theme, is_fill, read_fill};
use crate::error::Result;
use crate::xml::{Ev, Tag, XmlReader, decode_escapes, each_child};

/// Whether a part is of the newer kind: the namespace of its root element.
pub fn is_chartex(bytes: &[u8]) -> bool {
    const NS: &[u8] = b"drawing/2014/chartex";
    let head = &bytes[..bytes.len().min(4096)];
    head.windows(NS.len()).any(|w| w == NS)
}

/// The chart a part of the newer kind describes; see the module docs.
pub fn read_chartex(bytes: &[u8], part: &str, theme: &Theme) -> Chart {
    let palette: Vec<Rgba> = (1..=6)
        .map(|n| theme.color(&format!("accent{n}")))
        .collect();
    let mut chart = Chart {
        palette,
        visible_only: true,
        ..Chart::default()
    };
    if bytes.len() > crate::chart::MAX_PART {
        chart.not_shown.push("chart too large".to_owned());
        return chart;
    }
    let mut parser = Parser {
        theme,
        map: ColorMap::default(),
        data: Vec::new(),
        series: Vec::new(),
        axes: Vec::new(),
        points: 0,
    };
    if parser.parse(bytes, part, &mut chart).is_err() {
        chart.title = None;
        chart.legend = None;
        chart.not_shown.push("chart part".to_owned());
        return chart;
    }
    parser.finish(chart)
}

/// One `cx:strDim` or `cx:numDim`.
struct Dim {
    numeric: bool,
    kind: String,
    formula: Option<String>,
    /// The levels, in the order of the part: the first is the lowest.
    levels: Vec<Level>,
}

#[derive(Default)]
struct Level {
    count: usize,
    format: Option<String>,
    points: Vec<(usize, String)>,
}

struct Data {
    id: String,
    dims: Vec<Dim>,
}

/// A `cx:series` as read, before its data is looked up.
struct RawSeries {
    layout: String,
    data_id: Option<String>,
    series: ExSeries,
}

struct Parser<'a> {
    theme: &'a Theme,
    map: ColorMap,
    data: Vec<Data>,
    series: Vec<RawSeries>,
    axes: Vec<(ExAxis, bool)>,
    points: usize,
}

fn clip(text: String) -> String {
    if text.chars().count() <= MAX_TEXT {
        return text;
    }
    let mut out: String = text.chars().take(MAX_TEXT - 1).collect();
    out.push('…');
    out
}

fn val(tag: &Tag<'_>) -> Option<String> {
    tag.attr("val")
}

/// A number attribute that may say `auto`.
fn number(tag: &Tag<'_>, name: &str) -> Option<f64> {
    tag.attr_f64(name)
}

impl Parser<'_> {
    fn resolve(&self, spec: &ColorSpec) -> Rgba {
        ColorContext {
            theme: self.theme,
            map: &self.map,
            placeholder: None,
        }
        .resolve(spec)
    }

    fn parse(&mut self, bytes: &[u8], part: &str, chart: &mut Chart) -> Result<()> {
        let mut reader = XmlReader::new(bytes, part);
        if reader.find("chartSpace")?.is_none() {
            return Ok(());
        }
        each_child(&mut reader, |reader, child| match child.local() {
            b"chartData" => self.read_chart_data(reader),
            b"chart" => self.read_chart(reader, chart),
            b"spPr" => {
                chart.background = self.read_fill_of(reader)?.flatten();
                Ok(())
            }
            _ => reader.skip(),
        })
    }

    /// The fill of an `spPr`: `Some(None)` for none, `None` for not stated.
    fn read_fill_of(&mut self, reader: &mut XmlReader<'_>) -> Result<Option<Option<Rgba>>> {
        let mut fill = None;
        each_child(reader, |reader, child| {
            if is_fill(&child) {
                fill = match read_fill(reader, &child)? {
                    Some(FillSpec::None) => Some(None),
                    Some(FillSpec::Solid(color)) => Some(Some(self.resolve(&color))),
                    Some(FillSpec::Gradient(stops, _)) => {
                        stops.first().map(|(_, c)| Some(self.resolve(c)))
                    }
                    Some(FillSpec::Pattern(fg, bg)) => fg.or(bg).map(|c| Some(self.resolve(&c))),
                    _ => None,
                };
                Ok(())
            } else {
                reader.skip()
            }
        })?;
        Ok(fill)
    }

    fn read_chart_data(&mut self, reader: &mut XmlReader<'_>) -> Result<()> {
        each_child(reader, |reader, child| {
            if child.is("data") && self.data.len() < 64 {
                let id = child.attr("id").unwrap_or_default();
                let mut dims = Vec::new();
                each_child(reader, |reader, dim| {
                    let numeric = dim.is("numDim");
                    if (numeric || dim.is("strDim")) && dims.len() < 16 {
                        let kind = dim.attr("type").unwrap_or_default();
                        dims.push(self.read_dim(reader, numeric, kind)?);
                        Ok(())
                    } else {
                        reader.skip()
                    }
                })?;
                self.data.push(Data { id, dims });
                Ok(())
            } else {
                reader.skip()
            }
        })
    }

    fn read_dim(&mut self, reader: &mut XmlReader<'_>, numeric: bool, kind: String) -> Result<Dim> {
        let mut dim = Dim {
            numeric,
            kind,
            formula: None,
            levels: Vec::new(),
        };
        each_child(reader, |reader, child| match child.local() {
            b"f" => {
                let text = reader.text()?;
                dim.formula = Some(text.trim().to_owned()).filter(|t| !t.is_empty());
                Ok(())
            }
            b"lvl" if dim.levels.len() < MAX_EX_LEVELS => {
                let count = child
                    .attr_i64("ptCount")
                    .unwrap_or(0)
                    .clamp(0, MAX_EX_POINTS as i64) as usize;
                let mut level = Level {
                    count,
                    format: child.attr("formatCode"),
                    points: Vec::new(),
                };
                each_child(reader, |reader, pt| {
                    if pt.is("pt") {
                        let idx = pt.attr_i64("idx").unwrap_or(-1);
                        let text = reader.text()?;
                        if idx >= 0
                            && (idx as usize) < MAX_EX_POINTS
                            && self.points < 2 * MAX_EX_POINTS
                        {
                            self.points += 1;
                            level
                                .points
                                .push((idx as usize, clip(decode_escapes(&text).into_owned())));
                        }
                        Ok(())
                    } else {
                        reader.skip()
                    }
                })?;
                dim.levels.push(level);
                Ok(())
            }
            _ => reader.skip(),
        })?;
        Ok(dim)
    }

    fn read_chart(&mut self, reader: &mut XmlReader<'_>, chart: &mut Chart) -> Result<()> {
        each_child(reader, |reader, child| match child.local() {
            b"title" => {
                chart.title = Some(clip(self.read_title(reader)?));
                Ok(())
            }
            b"legend" => {
                chart.legend = Some(match child.attr("pos").as_deref() {
                    Some("b") => LegendPos::Bottom,
                    Some("t") => LegendPos::Top,
                    Some("l") => LegendPos::Left,
                    _ => LegendPos::Right,
                });
                reader.skip()
            }
            b"plotArea" => self.read_plot_area(reader, chart),
            _ => reader.skip(),
        })
    }

    /// The text of a title or axis title: the text saved with it, or its
    /// rich text. Empty for the automatic title.
    fn read_title(&mut self, reader: &mut XmlReader<'_>) -> Result<String> {
        let mut text = String::new();
        let mut depth = 1usize;
        let mut paragraph = false;
        loop {
            match reader.next()? {
                Ev::Open(tag) => {
                    depth += 1;
                    if tag.is("p") {
                        if paragraph && !text.is_empty() && !text.ends_with(' ') {
                            text.push(' ');
                        }
                        paragraph = true;
                    } else if tag.is("t") || tag.is("v") {
                        depth -= 1;
                        let t = reader.text()?;
                        if text.chars().count() < MAX_TEXT {
                            text.push_str(&decode_escapes(&t));
                        }
                    } else if tag.is("f") {
                        depth -= 1;
                        reader.skip()?;
                    }
                }
                Ev::Close => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(text.trim().to_owned());
                    }
                }
                Ev::Text(_) => {}
                Ev::Eof => return Ok(text),
            }
        }
    }

    fn read_plot_area(&mut self, reader: &mut XmlReader<'_>, chart: &mut Chart) -> Result<()> {
        each_child(reader, |reader, child| match child.local() {
            b"plotAreaRegion" => each_child(reader, |reader, item| {
                if item.is("series") && self.series.len() < MAX_EX_SERIES {
                    let raw = self.read_series(reader, &item)?;
                    self.series.push(raw);
                    Ok(())
                } else if item.is("spPr") {
                    chart.plot_background = self.read_fill_of(reader)?.flatten();
                    Ok(())
                } else {
                    reader.skip()
                }
            }),
            b"axis" if self.axes.len() < 8 => {
                let hidden = child.attr_bool("hidden").unwrap_or(false);
                let mut axis = ExAxis {
                    deleted: hidden,
                    gridlines: false,
                    ..ExAxis::default()
                };
                let mut is_value = false;
                each_child(reader, |reader, item| {
                    match item.local() {
                        b"valScaling" => {
                            is_value = true;
                            axis.min = number(&item, "min");
                            axis.max = number(&item, "max");
                            axis.major_unit = number(&item, "majorUnit").filter(|u| *u > 0.0);
                        }
                        b"majorGridlines" => axis.gridlines = true,
                        b"numFmt" => {
                            axis.format = item
                                .attr("formatCode")
                                .filter(|_| item.attr_bool("sourceLinked") != Some(true));
                        }
                        b"title" => {
                            axis.title = Some(clip(self.read_title(reader)?));
                            return Ok(());
                        }
                        b"tickLabels" => {}
                        _ => {}
                    }
                    reader.skip()
                })?;
                self.axes.push((axis, is_value));
                Ok(())
            }
            _ => reader.skip(),
        })
    }

    fn read_series(&mut self, reader: &mut XmlReader<'_>, tag: &Tag<'_>) -> Result<RawSeries> {
        let mut raw = RawSeries {
            layout: tag.attr("layoutId").unwrap_or_default(),
            data_id: None,
            series: ExSeries::default(),
        };
        let series = &mut raw.series;
        each_child(reader, |reader, child| match child.local() {
            b"tx" => {
                let name = self.read_title(reader)?;
                series.name = Some(name).filter(|n| !n.is_empty());
                Ok(())
            }
            b"spPr" => {
                series.fill = self.read_fill_of(reader)?.flatten();
                Ok(())
            }
            b"dataPt" => {
                let idx = child.attr_i64("idx").unwrap_or(-1);
                let mut fill = None;
                each_child(reader, |reader, item| {
                    if item.is("spPr") {
                        fill = self.read_fill_of(reader)?.flatten();
                        Ok(())
                    } else {
                        reader.skip()
                    }
                })?;
                if let Some(fill) = fill
                    && idx >= 0
                    && (idx as usize) < MAX_EX_POINTS
                    && series.point_fills.len() < 1_000
                {
                    series.point_fills.push((idx as usize, fill));
                }
                Ok(())
            }
            b"dataLabels" => {
                // Without a statement the value is shown.
                series.labels = ExLabels {
                    value: true,
                    ..ExLabels::default()
                };
                each_child(reader, |reader, item| {
                    match item.local() {
                        b"visibility" => {
                            series.labels = ExLabels {
                                value: item.attr_bool("value").unwrap_or(false),
                                category: item.attr_bool("categoryName").unwrap_or(false),
                                series: item.attr_bool("seriesName").unwrap_or(false),
                            };
                        }
                        b"numFmt" => {
                            series.label_format = item
                                .attr("formatCode")
                                .filter(|_| item.attr_bool("sourceLinked") != Some(true));
                        }
                        _ => {}
                    }
                    reader.skip()
                })
            }
            b"dataId" => {
                raw.data_id = val(&child);
                reader.skip()
            }
            b"layoutPr" => each_child(reader, |reader, item| {
                match item.local() {
                    b"subtotals" => {
                        return each_child(reader, |reader, idx| {
                            if let Some(i) = idx.attr_i64("val")
                                && i >= 0
                                && series.subtotals.len() < 10_000
                            {
                                series.subtotals.push(i as usize);
                            }
                            reader.skip()
                        });
                    }
                    b"binning" => {
                        let mut binning = Binning {
                            closed_left: item.attr("intervalClosed").as_deref() == Some("l"),
                            underflow: number(&item, "underflow"),
                            overflow: number(&item, "overflow"),
                            ..Binning::default()
                        };
                        each_child(reader, |reader, bin| {
                            match bin.local() {
                                b"binSize" => {
                                    binning.size = bin.attr_f64("val").filter(|v| *v > 0.0);
                                }
                                b"binCount" => {
                                    binning.count = bin
                                        .attr_i64("val")
                                        .filter(|c| *c > 0)
                                        .map(|c| c.min(100_000) as usize);
                                }
                                _ => {}
                            }
                            reader.skip()
                        })?;
                        series.binning = Some(binning);
                        return Ok(());
                    }
                    b"statistics" => {
                        series.quartile_inclusive =
                            item.attr("quartileMethod").as_deref() == Some("inclusive");
                    }
                    b"visibility" => {
                        let flag =
                            |name: &str, default: bool| item.attr_bool(name).unwrap_or(default);
                        series.connector_lines = flag("connectorLines", true);
                        series.mean_line = flag("meanLine", false);
                        series.mean_marker = flag("meanMarker", true);
                        series.outliers = flag("outliers", true);
                        series.inner_points = flag("nonoutliers", false);
                    }
                    _ => {}
                }
                reader.skip()
            }),
            _ => reader.skip(),
        })?;
        Ok(raw)
    }

    /// Attach each series' data and build the chart, or say what is not
    /// drawn.
    fn finish(mut self, mut chart: Chart) -> Chart {
        let kind_of = |layout: &str| match layout {
            "waterfall" => Some(ExKind::Waterfall),
            "funnel" => Some(ExKind::Funnel),
            "clusteredColumn" => Some(ExKind::Histogram),
            "boxWhisker" => Some(ExKind::BoxWhisker),
            "treemap" => Some(ExKind::Treemap),
            "sunburst" => Some(ExKind::Sunburst),
            _ => None,
        };
        let pareto = self.series.iter().any(|s| s.layout == "paretoLine");
        // A Pareto line alone has no columns to draw.
        let Some(kind) = self.series.iter().find_map(|s| kind_of(&s.layout)) else {
            let layout = self
                .series
                .first()
                .map(|s| s.layout.clone())
                .filter(|l| !l.is_empty())
                .unwrap_or_else(|| "chart".to_owned());
            chart.not_shown.push(layout);
            return chart;
        };
        let mut ex = ExChart::new(kind);
        ex.pareto = pareto && kind == ExKind::Histogram;
        for raw in std::mem::take(&mut self.series) {
            if kind_of(&raw.layout) != Some(kind) {
                continue;
            }
            let mut series = raw.series;
            let data = match &raw.data_id {
                Some(id) => self.data.iter().find(|d| d.id == *id),
                None => self.data.first(),
            };
            if let Some(data) = data {
                fill_data(&mut series, data);
            }
            ex.series.push(series);
        }
        // The first axis with a value scale is the value axis, the first
        // without one the category axis.
        let (mut got_value, mut got_category) = (false, false);
        for (axis, is_value) in std::mem::take(&mut self.axes) {
            if is_value && !got_value {
                got_value = true;
                ex.value_axis = axis;
            } else if !is_value && !got_category {
                got_category = true;
                ex.category_axis = axis;
            }
        }
        chart.ex = Some(Arc::new(ex));
        chart
    }
}

/// The categories and values of `data` into `series`.
fn fill_data(series: &mut ExSeries, data: &Data) {
    let cat = data
        .dims
        .iter()
        .find(|d| d.kind == "cat")
        .or_else(|| data.dims.iter().find(|d| !d.numeric && d.kind != "val"));
    let value = data
        .dims
        .iter()
        .find(|d| d.numeric && matches!(d.kind.as_str(), "val" | "size" | "y"))
        .or_else(|| data.dims.iter().find(|d| d.numeric));
    if let Some(cat) = cat {
        series.category_formula = cat.formula.clone();
        series.levels = cat
            .levels
            .iter()
            .map(|level| {
                let len = level
                    .count
                    .max(level.points.iter().map(|(i, _)| i + 1).max().unwrap_or(0))
                    .min(MAX_EX_POINTS);
                let mut out: Vec<Option<String>> = vec![None; len];
                for (i, text) in &level.points {
                    if let Some(slot) = out.get_mut(*i) {
                        *slot = Some(text.clone());
                    }
                }
                out
            })
            .collect();
    }
    if let Some(value) = value {
        series.value_formula = value.formula.clone();
        if let Some(level) = value.levels.first() {
            series.value_format = level.format.clone();
            let len = level
                .count
                .max(level.points.iter().map(|(i, _)| i + 1).max().unwrap_or(0))
                .min(MAX_EX_POINTS);
            let mut out = vec![f64::NAN; len];
            for (i, text) in &level.points {
                if let Some(slot) = out.get_mut(*i) {
                    *slot = text
                        .trim()
                        .parse::<f64>()
                        .ok()
                        .filter(|v| v.is_finite())
                        .unwrap_or(f64::NAN);
                }
            }
            series.values = out;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aster_sheets::chart::Chart;

    const NS: &str = "http://schemas.microsoft.com/office/drawing/2014/chartex";

    fn read(body: &str) -> Chart {
        let xml = format!(
            r#"<cx:chartSpace xmlns:cx="{NS}" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">{body}</cx:chartSpace>"#
        );
        read_chartex(xml.as_bytes(), "chartEx1.xml", &Theme::default())
    }

    fn data(cats: &[&str], vals: &[&str]) -> String {
        let pts = |items: &[&str]| {
            items
                .iter()
                .enumerate()
                .map(|(i, t)| format!(r#"<cx:pt idx="{i}">{t}</cx:pt>"#))
                .collect::<String>()
        };
        format!(
            r#"<cx:chartData><cx:data id="0"><cx:strDim type="cat"><cx:f>Sheet1!$A$2:$A$9</cx:f><cx:lvl ptCount="{}">{}</cx:lvl></cx:strDim><cx:numDim type="val"><cx:f>Sheet1!$B$2:$B$9</cx:f><cx:lvl ptCount="{}" formatCode="General">{}</cx:lvl></cx:numDim></cx:data></cx:chartData>"#,
            cats.len(),
            pts(cats),
            vals.len(),
            pts(vals)
        )
    }

    fn chart_with(layout: &str, layout_pr: &str, extra: &str) -> String {
        format!(
            r#"{}<cx:chart><cx:title pos="t"><cx:tx><cx:txData><cx:v>Cash</cx:v></cx:txData></cx:tx></cx:title><cx:plotArea><cx:plotAreaRegion><cx:series layoutId="{layout}"><cx:tx><cx:txData><cx:v>Flow</cx:v></cx:txData></cx:tx><cx:dataId val="0"/>{layout_pr}</cx:series></cx:plotAreaRegion>{extra}</cx:plotArea><cx:legend pos="b"/></cx:chart>"#,
            data(
                &["Start", "Sales", "Costs", "End"],
                &["100", "50", "-30", "120"]
            )
        )
    }

    #[test]
    fn the_namespace_tells_the_kind_of_part() {
        assert!(is_chartex(
            format!(r#"<cx:chartSpace xmlns:cx="{NS}"/>"#).as_bytes()
        ));
        assert!(!is_chartex(
            b"<c:chartSpace xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\"/>"
        ));
    }

    #[test]
    fn a_waterfall_is_read_with_its_data_title_legend_and_totals() {
        let chart = read(&chart_with(
            "waterfall",
            r#"<cx:dataLabels pos="outEnd"><cx:visibility seriesName="0" categoryName="0" value="1"/></cx:dataLabels><cx:layoutPr><cx:subtotals><cx:idx val="0"/><cx:idx val="3"/></cx:subtotals></cx:layoutPr>"#,
            "",
        ));
        assert_eq!(chart.title.as_deref(), Some("Cash"));
        assert_eq!(chart.legend, Some(LegendPos::Bottom));
        let ex = chart.ex.expect("a chart of the newer kind");
        assert_eq!(ex.kind, ExKind::Waterfall);
        let s = &ex.series[0];
        assert_eq!(s.name.as_deref(), Some("Flow"));
        assert_eq!(s.values, vec![100.0, 50.0, -30.0, 120.0]);
        assert_eq!(s.category(2), Some("Costs"));
        assert_eq!(s.subtotals, vec![0, 3]);
        assert!(s.labels.value && !s.labels.category);
        assert_eq!(s.value_formula.as_deref(), Some("Sheet1!$B$2:$B$9"));
    }

    #[test]
    fn a_histogram_reads_its_binning_and_a_pareto_line_is_noted() {
        let chart = read(&chart_with(
            "clusteredColumn",
            r#"<cx:layoutPr><cx:binning intervalClosed="l" underflow="5" overflow="auto"><cx:binSize val="2.5"/></cx:binning></cx:layoutPr>"#,
            "",
        ));
        let ex = chart.ex.unwrap();
        assert_eq!(ex.kind, ExKind::Histogram);
        let b = ex.series[0].binning.unwrap();
        assert!(b.closed_left);
        assert_eq!(
            (b.size, b.underflow, b.overflow),
            (Some(2.5), Some(5.0), None)
        );
        assert!(!ex.pareto);
        let with_line = chart_with("clusteredColumn", "", "").replace(
            "</cx:series>",
            r#"</cx:series><cx:series layoutId="paretoLine"><cx:dataId val="0"/></cx:series>"#,
        );
        let ex = read(&with_line).ex.unwrap();
        assert!(ex.pareto);
        assert_eq!(ex.series.len(), 1);
    }

    #[test]
    fn a_box_chart_reads_how_it_counts_quartiles_and_what_it_shows() {
        let chart = read(&chart_with(
            "boxWhisker",
            r#"<cx:layoutPr><cx:visibility meanLine="1" meanMarker="0" nonoutliers="1" outliers="0"/><cx:statistics quartileMethod="inclusive"/></cx:layoutPr>"#,
            "",
        ));
        let s = &chart.ex.unwrap().series[0];
        assert!(s.quartile_inclusive && s.mean_line && s.inner_points);
        assert!(!s.mean_marker && !s.outliers);
    }

    #[test]
    fn a_treemap_keeps_all_levels_and_the_axis_scale_is_read() {
        let xml = format!(
            r#"<cx:chartData><cx:data id="0"><cx:strDim type="cat"><cx:lvl ptCount="3"><cx:pt idx="0">a</cx:pt><cx:pt idx="1">b</cx:pt><cx:pt idx="2">c</cx:pt></cx:lvl><cx:lvl ptCount="3"><cx:pt idx="0">A</cx:pt><cx:pt idx="2">B</cx:pt></cx:lvl></cx:strDim><cx:numDim type="size"><cx:lvl ptCount="3"><cx:pt idx="0">1</cx:pt><cx:pt idx="1">2</cx:pt><cx:pt idx="2">3</cx:pt></cx:lvl></cx:numDim></cx:data></cx:chartData><cx:chart><cx:plotArea><cx:plotAreaRegion><cx:series layoutId="treemap"><cx:dataId val="0"/></cx:series></cx:plotAreaRegion><cx:axis id="1"><cx:valScaling min="0" max="10" majorUnit="2"/><cx:majorGridlines/><cx:title><cx:tx><cx:txData><cx:v>Amount</cx:v></cx:txData></cx:tx></cx:title></cx:axis></cx:plotArea></cx:chart>"#
        );
        let ex = read(&xml).ex.unwrap();
        assert_eq!(ex.kind, ExKind::Treemap);
        let s = &ex.series[0];
        assert_eq!(s.levels.len(), 2);
        assert_eq!(
            s.levels[1],
            vec![Some("A".to_owned()), None, Some("B".to_owned())]
        );
        assert_eq!(s.values, vec![1.0, 2.0, 3.0]);
        assert_eq!(ex.value_axis.max, Some(10.0));
        assert_eq!(ex.value_axis.major_unit, Some(2.0));
        assert_eq!(ex.value_axis.title.as_deref(), Some("Amount"));
        assert!(ex.value_axis.gridlines);
    }

    #[test]
    fn colours_come_from_the_part() {
        let chart = read(&chart_with(
            "funnel",
            r#"<cx:dataPt idx="1"><cx:spPr><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></cx:spPr></cx:dataPt><cx:spPr><a:solidFill><a:srgbClr val="00FF00"/></a:solidFill></cx:spPr>"#,
            "",
        ));
        let s = &chart.ex.unwrap().series[0];
        assert_eq!(s.fill, Some([0, 255, 0, 255]));
        assert_eq!(s.point_fills, vec![(1, [255, 0, 0, 255])]);
    }

    #[test]
    fn other_kinds_and_broken_or_hostile_parts_leave_nothing_to_draw() {
        let map = read(&chart_with("regionMap", "", ""));
        assert!(map.ex.is_none());
        assert_eq!(map.not_shown, vec!["regionMap".to_owned()]);
        let broken = read_chartex(
            b"<cx:chartSpace xmlns:cx=\"x\"><cx:chart>",
            "c.xml",
            &Theme::default(),
        );
        assert!(broken.ex.is_none());
        let empty = read("");
        assert!(empty.ex.is_none());
        // A huge point count and index are cut.
        let hostile = read(
            r#"<cx:chartData><cx:data id="0"><cx:numDim type="val"><cx:lvl ptCount="999999999999"><cx:pt idx="4000000000">1</cx:pt><cx:pt idx="2">x</cx:pt></cx:lvl></cx:numDim></cx:data></cx:chartData><cx:chart><cx:plotArea><cx:plotAreaRegion><cx:series layoutId="waterfall"><cx:dataId val="0"/></cx:series></cx:plotAreaRegion></cx:plotArea></cx:chart>"#,
        );
        let s = &hostile.ex.unwrap().series[0];
        assert_eq!(s.values.len(), MAX_EX_POINTS);
        assert!(s.values[2].is_nan());
        // Nesting too deep is an error, not a crash.
        let deep = format!(
            r#"<cx:chartSpace xmlns:cx="{NS}">{}</cx:chartSpace>"#,
            "<cx:x>".repeat(5_000)
        );
        let _ = read_chartex(deep.as_bytes(), "c.xml", &Theme::default());
    }
}
