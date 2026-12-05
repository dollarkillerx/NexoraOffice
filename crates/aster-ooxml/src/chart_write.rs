//! Writing a classic chart part (`xl/charts/chartN.xml`) from the model: a
//! new chart, or one that was edited.
//!
//! The elements are those Excel itself writes for a default chart of each
//! kind (column, stacked column, bar, line with markers, pie, doughnut, area,
//! scatter), in the order the schema (CT_ChartSpace, CT_Chart, CT_PlotArea,
//! CT_BarChart ...) demands, so that Excel opens the file without offering a
//! repair. What the model does not carry (fonts, effects, trend lines) is not
//! written; a chart with such parts is not edited (see
//! `aster_sheets::chart_make`), so nothing is lost by writing it again.
//!
//! The values of the cells go into `numCache` and `strCache` as Excel does,
//! so other programs that do not calculate (a preview, a converter) show the
//! chart too. At most [`MAX_CACHE`] points are cached per reference.

use aster_sheets::chart::{
    AxisKind, AxisSide, Chart, ChartAxis, Grouping, LegendPos, MarkerSymbol, Plot, PlotKind,
    Series, Source,
};
use aster_sheets::{Rgba, Value, Workbook};

/// Most points cached for one reference.
pub const MAX_CACHE: usize = 20_000;

const C_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const A_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const R_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// Pixels to EMU.
const EMU: f64 = 9_525.0;

fn esc(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' | '\n' => out.push(c),
            c if (c as u32) < 0x20 || c == '\u{FFFE}' || c == '\u{FFFF}' => {}
            c => out.push(c),
        }
    }
    out
}

/// The part for `chart` with the values of `book`'s cells cached, or `None`
/// for a chart of the newer kind, which is not written here.
pub fn chart_xml(chart: &Chart, book: &Workbook) -> Option<String> {
    if chart.ex.is_some() {
        return None;
    }
    let mut x = String::with_capacity(8 * 1024);
    x.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n");
    x.push_str(&format!(
        "<c:chartSpace xmlns:c=\"{C_NS}\" xmlns:a=\"{A_NS}\" xmlns:r=\"{R_NS}\">"
    ));
    x.push_str(&format!(
        "<c:date1904 val=\"{}\"/><c:roundedCorners val=\"0\"/>",
        u8::from(book.date1904)
    ));
    x.push_str("<c:chart>");
    match &chart.title {
        Some(text) => {
            x.push_str(&title_xml(text, false));
            x.push_str("<c:autoTitleDeleted val=\"0\"/>");
        }
        None => x.push_str("<c:autoTitleDeleted val=\"1\"/>"),
    }
    x.push_str("<c:plotArea><c:layout/>");
    let mut index = 0usize;
    for plot in &chart.plots {
        plot_xml(&mut x, chart, plot, book, &mut index);
    }
    for axis in &chart.axes {
        axis_xml(&mut x, chart, axis);
    }
    match chart.plot_background {
        Some(color) => x.push_str(&format!(
            "<c:spPr><a:solidFill>{}</a:solidFill><a:ln><a:noFill/></a:ln></c:spPr>",
            color_xml(Some(color), 0)
        )),
        None => x.push_str("<c:spPr><a:noFill/><a:ln><a:noFill/></a:ln><a:effectLst/></c:spPr>"),
    }
    x.push_str("</c:plotArea>");
    if let Some(position) = chart.legend {
        let pos = match position {
            LegendPos::Top => "t",
            LegendPos::Bottom => "b",
            LegendPos::Left => "l",
            LegendPos::Right => "r",
        };
        x.push_str(&format!(
            "<c:legend><c:legendPos val=\"{pos}\"/><c:overlay val=\"0\"/><c:spPr><a:noFill/><a:ln><a:noFill/></a:ln><a:effectLst/></c:spPr></c:legend>"
        ));
    }
    x.push_str(&format!(
        "<c:plotVisOnly val=\"{}\"/><c:dispBlanksAs val=\"gap\"/>",
        u8::from(chart.visible_only)
    ));
    x.push_str("</c:chart>");
    match chart.background {
        Some(color) => x.push_str(&format!(
            "<c:spPr><a:solidFill>{}</a:solidFill><a:ln w=\"9525\" cap=\"flat\" cmpd=\"sng\" algn=\"ctr\"><a:solidFill>{}</a:solidFill><a:round/></a:ln><a:effectLst/></c:spPr>",
            color_xml(Some(color), 0),
            GREY_LINE
        )),
        None => x.push_str(&format!(
            "<c:spPr><a:solidFill><a:schemeClr val=\"bg1\"/></a:solidFill><a:ln w=\"9525\" cap=\"flat\" cmpd=\"sng\" algn=\"ctr\"><a:solidFill>{GREY_LINE}</a:solidFill><a:round/></a:ln><a:effectLst/></c:spPr>"
        )),
    }
    x.push_str("<c:txPr><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr/></a:pPr><a:endParaRPr lang=\"en-US\"/></a:p></c:txPr>");
    x.push_str("</c:chartSpace>");
    Some(x)
}

const GREY_LINE: &str =
    "<a:schemeClr val=\"tx1\"><a:lumMod val=\"15000\"/><a:lumOff val=\"85000\"/></a:schemeClr>";

/// A colour: the one given, or (`None`) the theme accent that series (or
/// slice) number `index` takes, with the darker and lighter turns Excel
/// uses after the sixth.
fn color_xml(color: Option<Rgba>, index: usize) -> String {
    match color {
        Some([r, g, b, a]) => {
            if a == 255 {
                format!("<a:srgbClr val=\"{r:02X}{g:02X}{b:02X}\"/>")
            } else {
                format!(
                    "<a:srgbClr val=\"{r:02X}{g:02X}{b:02X}\"><a:alpha val=\"{}\"/></a:srgbClr>",
                    (f64::from(a) / 255.0 * 100_000.0).round() as u32
                )
            }
        }
        None => {
            let accent = index % 6 + 1;
            match index / 6 {
                0 => format!("<a:schemeClr val=\"accent{accent}\"/>"),
                t if t % 2 == 1 => format!(
                    "<a:schemeClr val=\"accent{accent}\"><a:lumMod val=\"60000\"/></a:schemeClr>"
                ),
                _ => format!(
                    "<a:schemeClr val=\"accent{accent}\"><a:lumMod val=\"60000\"/><a:lumOff val=\"40000\"/></a:schemeClr>"
                ),
            }
        }
    }
}

fn title_xml(text: &str, vertical: bool) -> String {
    let body = if vertical {
        "<a:bodyPr rot=\"-5400000\" vert=\"horz\"/>"
    } else {
        "<a:bodyPr/>"
    };
    if text.is_empty() {
        // The automatic title: the series' name, or "Chart Title".
        "<c:title><c:overlay val=\"0\"/><c:spPr><a:noFill/><a:ln><a:noFill/></a:ln><a:effectLst/></c:spPr></c:title>".to_owned()
    } else {
        format!(
            "<c:title><c:tx><c:rich>{body}<a:lstStyle/><a:p><a:pPr><a:defRPr/></a:pPr><a:r><a:rPr lang=\"en-US\"/><a:t>{}</a:t></a:r></a:p></c:rich></c:tx><c:overlay val=\"0\"/><c:spPr><a:noFill/><a:ln><a:noFill/></a:ln><a:effectLst/></c:spPr></c:title>",
            esc(text)
        )
    }
}

fn num(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}

/// `<c:strRef>` for a name or categories read as text.
fn str_ref(f: &str, texts: &[String]) -> String {
    let take = texts.len().min(MAX_CACHE);
    let mut x = format!(
        "<c:strRef><c:f>{}</c:f><c:strCache><c:ptCount val=\"{take}\"/>",
        esc(f)
    );
    for (i, t) in texts.iter().take(take).enumerate() {
        if !t.is_empty() {
            x.push_str(&format!("<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>", esc(t)));
        }
    }
    x.push_str("</c:strCache></c:strRef>");
    x
}

fn num_ref(f: &str, values: &[Value], format: Option<&str>) -> String {
    let take = values.len().min(MAX_CACHE);
    let mut x = format!(
        "<c:numRef><c:f>{}</c:f><c:numCache><c:formatCode>{}</c:formatCode><c:ptCount val=\"{take}\"/>",
        esc(f),
        esc(format.unwrap_or("General"))
    );
    for (i, v) in values.iter().take(take).enumerate() {
        if let Value::Number(n) = v
            && n.is_finite()
        {
            x.push_str(&format!("<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>", num(*n)));
        }
    }
    x.push_str("</c:numCache></c:numRef>");
    x
}

/// A series' name: a cell, or literal text.
fn name_xml(source: &Source, book: &Workbook) -> String {
    match &source.formula {
        Some(f) => {
            let cache = book.source_cache(source);
            format!(
                "<c:tx>{}</c:tx>",
                str_ref(f, &cache.texts[..cache.texts.len().min(1)])
            )
        }
        None => {
            let text = source
                .cached
                .first()
                .map(|v| match v {
                    Value::Text(t) => t.to_string(),
                    Value::Number(n) => num(*n),
                    _ => String::new(),
                })
                .unwrap_or_default();
            format!("<c:tx><c:v>{}</c:v></c:tx>", esc(&text))
        }
    }
}

/// Categories or x values.
fn cat_xml(tag: &str, source: &Source, book: &Workbook) -> String {
    let cache = book.source_cache(source);
    let all_numbers = !cache.values.is_empty()
        && cache
            .values
            .iter()
            .all(|v| matches!(v, Value::Number(_) | Value::Empty))
        && cache.values.iter().any(|v| matches!(v, Value::Number(_)));
    let inner = match &source.formula {
        Some(f) if all_numbers => num_ref(f, &cache.values, cache.format.as_deref()),
        Some(f) => str_ref(f, &cache.texts),
        None if all_numbers => format!(
            "<c:numLit><c:formatCode>General</c:formatCode><c:ptCount val=\"{}\"/>{}</c:numLit>",
            cache.values.len().min(MAX_CACHE),
            cache
                .values
                .iter()
                .take(MAX_CACHE)
                .enumerate()
                .filter_map(|(i, v)| match v {
                    Value::Number(n) =>
                        Some(format!("<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>", num(*n))),
                    _ => None,
                })
                .collect::<String>()
        ),
        None => format!(
            "<c:strLit><c:ptCount val=\"{}\"/>{}</c:strLit>",
            cache.texts.len().min(MAX_CACHE),
            cache
                .texts
                .iter()
                .take(MAX_CACHE)
                .enumerate()
                .filter(|(_, t)| !t.is_empty())
                .map(|(i, t)| format!("<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>", esc(t)))
                .collect::<String>()
        ),
    };
    format!("<c:{tag}>{inner}</c:{tag}>")
}

fn values_xml(tag: &str, source: &Source, book: &Workbook) -> String {
    let cache = book.source_cache(source);
    let inner = match &source.formula {
        Some(f) => num_ref(f, &cache.values, cache.format.as_deref()),
        None => format!(
            "<c:numLit><c:formatCode>General</c:formatCode><c:ptCount val=\"{}\"/>{}</c:numLit>",
            cache.values.len().min(MAX_CACHE),
            cache
                .values
                .iter()
                .take(MAX_CACHE)
                .enumerate()
                .filter_map(|(i, v)| match v {
                    Value::Number(n) if n.is_finite() =>
                        Some(format!("<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>", num(*n))),
                    _ => None,
                })
                .collect::<String>()
        ),
    };
    format!("<c:{tag}>{inner}</c:{tag}>")
}

fn line_xml(series: &Series, index: usize, default_width: f64) -> String {
    if series.no_line {
        return "<a:ln w=\"28575\" cap=\"rnd\"><a:noFill/><a:round/></a:ln>".to_owned();
    }
    let width = series.line_width.map_or(default_width, |w| w * EMU).round() as i64;
    format!(
        "<a:ln w=\"{width}\" cap=\"rnd\"><a:solidFill>{}</a:solidFill><a:round/></a:ln>",
        color_xml(series.line, index)
    )
}

fn marker_xml(series: &Series, index: usize) -> String {
    let m = &series.marker;
    let symbol = match m.symbol {
        MarkerSymbol::Auto => return String::new(),
        MarkerSymbol::None => return "<c:marker><c:symbol val=\"none\"/></c:marker>".to_owned(),
        MarkerSymbol::Circle => "circle",
        MarkerSymbol::Square => "square",
        MarkerSymbol::Diamond => "diamond",
        MarkerSymbol::Triangle => "triangle",
    };
    let size = m
        .size
        .map_or(5, |px| (px * 72.0 / 96.0).round().clamp(2.0, 72.0) as u32);
    let color = color_xml(m.fill.or(series.line), index);
    format!(
        "<c:marker><c:symbol val=\"{symbol}\"/><c:size val=\"{size}\"/><c:spPr><a:solidFill>{color}</a:solidFill><a:ln w=\"9525\"><a:solidFill>{color}</a:solidFill></a:ln><a:effectLst/></c:spPr></c:marker>"
    )
}

fn labels_xml(series: &Series) -> String {
    let l = series.labels;
    if !(l.value || l.percent || l.category) {
        return String::new();
    }
    format!(
        "<c:dLbls><c:spPr><a:noFill/><a:ln><a:noFill/></a:ln></c:spPr><c:showLegendKey val=\"0\"/><c:showVal val=\"{}\"/><c:showCatName val=\"{}\"/><c:showSerName val=\"0\"/><c:showPercent val=\"{}\"/><c:showBubbleSize val=\"0\"/></c:dLbls>",
        u8::from(l.value),
        u8::from(l.category),
        u8::from(l.percent)
    )
}

const PLOT_LABELS_OFF: &str = "<c:dLbls><c:showLegendKey val=\"0\"/><c:showVal val=\"0\"/><c:showCatName val=\"0\"/><c:showSerName val=\"0\"/><c:showPercent val=\"0\"/><c:showBubbleSize val=\"0\"/></c:dLbls>";

fn series_xml(
    x: &mut String,
    plot: &Plot,
    series: &Series,
    book: &Workbook,
    index: usize,
    slices: usize,
) {
    x.push_str(&format!(
        "<c:ser><c:idx val=\"{index}\"/><c:order val=\"{index}\"/>"
    ));
    if let Some(name) = &series.name {
        x.push_str(&name_xml(name, book));
    }
    // Shape properties, then what is particular to the kind.
    match plot.kind {
        PlotKind::Bar { .. } => {
            x.push_str(&format!(
                "<c:spPr>{}<a:ln><a:noFill/></a:ln><a:effectLst/></c:spPr><c:invertIfNegative val=\"0\"/>",
                if series.no_fill {
                    "<a:noFill/>".to_owned()
                } else {
                    format!("<a:solidFill>{}</a:solidFill>", color_xml(series.fill, index))
                }
            ));
        }
        PlotKind::Area { .. } => {
            x.push_str(&format!(
                "<c:spPr>{}<a:ln><a:noFill/></a:ln><a:effectLst/></c:spPr>",
                if series.no_fill {
                    "<a:noFill/>".to_owned()
                } else {
                    format!(
                        "<a:solidFill>{}</a:solidFill>",
                        color_xml(series.fill, index)
                    )
                }
            ));
        }
        PlotKind::Line { .. } => {
            x.push_str(&format!(
                "<c:spPr>{}<a:effectLst/></c:spPr>",
                line_xml(series, index, 28_575.0)
            ));
            x.push_str(&marker_xml(series, index));
        }
        PlotKind::Scatter => {
            x.push_str(&format!(
                "<c:spPr>{}<a:effectLst/></c:spPr>",
                line_xml(series, index, 19_050.0)
            ));
            x.push_str(&marker_xml(series, index));
        }
        PlotKind::Pie { .. } => {
            x.push_str("<c:spPr><a:ln w=\"19050\"><a:solidFill><a:schemeClr val=\"lt1\"/></a:solidFill></a:ln><a:effectLst/></c:spPr>");
            for slice in 0..slices {
                let color = series
                    .point_fills
                    .iter()
                    .find(|(i, _)| *i == slice)
                    .map(|(_, c)| *c);
                x.push_str(&format!(
                    "<c:dPt><c:idx val=\"{slice}\"/><c:bubble3D val=\"0\"/><c:spPr><a:solidFill>{}</a:solidFill><a:ln w=\"19050\"><a:solidFill><a:schemeClr val=\"lt1\"/></a:solidFill></a:ln><a:effectLst/></c:spPr></c:dPt>",
                    color_xml(color, slice)
                ));
            }
        }
    }
    x.push_str(&labels_xml(series));
    let scatter = matches!(plot.kind, PlotKind::Scatter);
    if let Some(cat) = &series.categories {
        x.push_str(&cat_xml(if scatter { "xVal" } else { "cat" }, cat, book));
    }
    if let Some(values) = &series.values {
        x.push_str(&values_xml(
            if scatter { "yVal" } else { "val" },
            values,
            book,
        ));
    }
    if matches!(plot.kind, PlotKind::Line { .. } | PlotKind::Scatter) {
        x.push_str(&format!("<c:smooth val=\"{}\"/>", u8::from(series.smooth)));
    }
    x.push_str("</c:ser>");
}

fn grouping(g: Grouping) -> &'static str {
    match g {
        Grouping::Clustered => "clustered",
        Grouping::Stacked => "stacked",
        Grouping::Percent => "percentStacked",
    }
}

fn plot_xml(x: &mut String, chart: &Chart, plot: &Plot, book: &Workbook, index: &mut usize) {
    let (open, close) = match plot.kind {
        PlotKind::Bar { .. } => ("barChart", "barChart"),
        PlotKind::Line { .. } => ("lineChart", "lineChart"),
        PlotKind::Area { .. } => ("areaChart", "areaChart"),
        PlotKind::Pie { hole: None, .. } => ("pieChart", "pieChart"),
        PlotKind::Pie { hole: Some(_), .. } => ("doughnutChart", "doughnutChart"),
        PlotKind::Scatter => ("scatterChart", "scatterChart"),
    };
    x.push_str(&format!("<c:{open}>"));
    match plot.kind {
        PlotKind::Bar {
            horizontal,
            grouping: g,
            ..
        } => x.push_str(&format!(
            "<c:barDir val=\"{}\"/><c:grouping val=\"{}\"/><c:varyColors val=\"0\"/>",
            if horizontal { "bar" } else { "col" },
            grouping(g)
        )),
        PlotKind::Line { grouping: g } => x.push_str(&format!(
            "<c:grouping val=\"{}\"/><c:varyColors val=\"0\"/>",
            if g == Grouping::Clustered {
                "standard"
            } else {
                grouping(g)
            }
        )),
        PlotKind::Area { grouping: g } => x.push_str(&format!(
            "<c:grouping val=\"{}\"/><c:varyColors val=\"0\"/>",
            if g == Grouping::Clustered {
                "standard"
            } else {
                grouping(g)
            }
        )),
        PlotKind::Pie { .. } => x.push_str("<c:varyColors val=\"1\"/>"),
        PlotKind::Scatter => {
            x.push_str("<c:scatterStyle val=\"lineMarker\"/><c:varyColors val=\"0\"/>")
        }
    }
    // How many points a pie's slices are coloured for.
    let slices = if matches!(plot.kind, PlotKind::Pie { .. }) {
        plot.series
            .first()
            .and_then(|s| s.categories.as_ref().or(s.values.as_ref()))
            .map_or(0, |s| book.source_cache(s).values.len())
            .min(aster_sheets::chart::MAX_SLICES)
    } else {
        0
    };
    for series in &plot.series {
        series_xml(x, plot, series, book, *index, slices);
        *index += 1;
    }
    x.push_str(PLOT_LABELS_OFF);
    match plot.kind {
        PlotKind::Bar { gap, overlap, .. } => x.push_str(&format!(
            "<c:gapWidth val=\"{}\"/><c:overlap val=\"{}\"/>",
            num(gap.round()),
            num(overlap.round())
        )),
        PlotKind::Line { .. } => x.push_str("<c:marker val=\"1\"/>"),
        PlotKind::Pie { first_angle, hole } => {
            x.push_str(&format!(
                "<c:firstSliceAng val=\"{}\"/>",
                (first_angle.rem_euclid(360.0)).round() as u32
            ));
            if let Some(hole) = hole {
                x.push_str(&format!(
                    "<c:holeSize val=\"{}\"/>",
                    (hole * 100.0).round().clamp(10.0, 90.0) as u32
                ));
            }
        }
        _ => {}
    }
    for id in &plot.axes {
        x.push_str(&format!("<c:axId val=\"{id}\"/>"));
    }
    let _ = chart;
    x.push_str(&format!("</c:{close}>"));
}

fn axis_xml(x: &mut String, chart: &Chart, axis: &ChartAxis) {
    let tag = match axis.kind {
        AxisKind::Category => "catAx",
        AxisKind::Date => "dateAx",
        AxisKind::Value => "valAx",
    };
    x.push_str(&format!("<c:{tag}><c:axId val=\"{}\"/>", axis.id));
    x.push_str("<c:scaling>");
    if let Some(base) = axis.log_base {
        x.push_str(&format!("<c:logBase val=\"{}\"/>", num(base)));
    }
    x.push_str(&format!(
        "<c:orientation val=\"{}\"/>",
        if axis.reversed { "maxMin" } else { "minMax" }
    ));
    if let Some(max) = axis.max {
        x.push_str(&format!("<c:max val=\"{}\"/>", num(max)));
    }
    if let Some(min) = axis.min {
        x.push_str(&format!("<c:min val=\"{}\"/>", num(min)));
    }
    x.push_str("</c:scaling>");
    x.push_str(&format!("<c:delete val=\"{}\"/>", u8::from(axis.deleted)));
    let pos = match axis.side {
        AxisSide::Left => "l",
        AxisSide::Right => "r",
        AxisSide::Top => "t",
        AxisSide::Bottom => "b",
    };
    x.push_str(&format!("<c:axPos val=\"{pos}\"/>"));
    if axis.gridlines {
        x.push_str(&format!(
            "<c:majorGridlines><c:spPr><a:ln w=\"9525\" cap=\"flat\" cmpd=\"sng\" algn=\"ctr\"><a:solidFill>{GREY_LINE}</a:solidFill><a:round/></a:ln><a:effectLst/></c:spPr></c:majorGridlines>"
        ));
    }
    if let Some(title) = &axis.title {
        let vertical = matches!(axis.side, AxisSide::Left | AxisSide::Right);
        x.push_str(&title_xml(title, vertical));
    }
    match &axis.format {
        Some(code) => x.push_str(&format!(
            "<c:numFmt formatCode=\"{}\" sourceLinked=\"0\"/>",
            esc(code)
        )),
        None if axis.kind == AxisKind::Value => {
            x.push_str("<c:numFmt formatCode=\"General\" sourceLinked=\"1\"/>")
        }
        None => {}
    }
    x.push_str("<c:majorTickMark val=\"none\"/><c:minorTickMark val=\"none\"/>");
    x.push_str(&format!(
        "<c:tickLblPos val=\"{}\"/>",
        if axis.labels { "nextTo" } else { "none" }
    ));
    x.push_str(&format!(
        "<c:spPr><a:noFill/><a:ln w=\"9525\" cap=\"flat\" cmpd=\"sng\" algn=\"ctr\"><a:solidFill>{GREY_LINE}</a:solidFill><a:round/></a:ln><a:effectLst/></c:spPr>"
    ));
    // The axis it crosses: the other one of a plot it is measured on.
    let cross = chart
        .plots
        .iter()
        .find(|p| p.axes.contains(&axis.id))
        .and_then(|p| p.axes.iter().copied().find(|id| *id != axis.id))
        .or_else(|| chart.axes.iter().map(|a| a.id).find(|id| *id != axis.id))
        .unwrap_or(axis.id);
    x.push_str(&format!("<c:crossAx val=\"{cross}\"/>"));
    x.push_str(&format!(
        "<c:crosses val=\"{}\"/>",
        if matches!(axis.side, AxisSide::Right | AxisSide::Top) {
            "max"
        } else {
            "autoZero"
        }
    ));
    match axis.kind {
        AxisKind::Value => {
            let between = chart
                .plots
                .iter()
                .find(|p| p.axes.contains(&axis.id))
                .is_some_and(|p| matches!(p.kind, PlotKind::Bar { .. } | PlotKind::Line { .. }));
            x.push_str(&format!(
                "<c:crossBetween val=\"{}\"/>",
                if between { "between" } else { "midCat" }
            ));
            if let Some(unit) = axis.major_unit {
                x.push_str(&format!("<c:majorUnit val=\"{}\"/>", num(unit)));
            }
        }
        AxisKind::Category => x.push_str(
            "<c:auto val=\"1\"/><c:lblAlgn val=\"ctr\"/><c:lblOffset val=\"100\"/><c:noMultiLvlLbl val=\"0\"/>",
        ),
        AxisKind::Date => x.push_str(
            "<c:auto val=\"1\"/><c:lblOffset val=\"100\"/><c:baseTimeUnit val=\"days\"/>",
        ),
    }
    x.push_str(&format!("</c:{tag}>"));
}
