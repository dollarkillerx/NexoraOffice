//! Making and editing charts: a chart from a block of cells, a change of
//! type, rows and columns switched, the data range, title, legend, data
//! labels, axis titles and colours.
//!
//! These are plain functions of the workbook and the chart, so the window's
//! menus, the assistant's tools and the tests all use the same code. None of
//! them touches the sheet: they return the new [`Chart`] (the old one is
//! the undo step) or say why they cannot.
//!
//! # How the cells are read, as Excel does
//!
//! A block of cells is laid out as series in columns (when it has at least
//! as many rows of data as columns) or in rows. The first row is a header,
//! the series' names, when it has text and no numbers; the first column is
//! the categories when it has text and no numbers, or when the block's top
//! left cell is empty and both the first row and column have something. A
//! scatter chart takes a first column of numbers as the x values. A single
//! cell stands for the block of data around it.
//!
//! # What it keeps and what it does not
//!
//! Series are always references to cells (`Sheet1!$B$2:$B$9`); a chart
//! follows its cells. Changing the type or the data starts the series' looks
//! over (colours, markers); the title, legend, labels and axis titles stay.

use std::sync::Arc;

use crate::address::{CellRange, CellRef, MAX_COLUMNS, MAX_ROWS};
use crate::chart::{
    AxisKind, AxisSide, Chart, ChartAxis, Grouping, Labels, LegendPos, MAX_SERIES, Marker,
    MarkerSymbol, Plot, PlotKind, Series, cell_source, parse_areas,
};
use crate::model::{Sheet, Value, Workbook};
use crate::sheets::qualifier;
use crate::style::Rgba;
use crate::validation::parse_range;

/// The kinds of chart the window makes: Excel's own names are
/// "Clustered Column", "Stacked Column", "Clustered Bar", "Line with
/// Markers", "Pie", "Doughnut", "Area" and "Scatter".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChartKind {
    Column,
    ColumnStacked,
    Bar,
    Line,
    Pie,
    Doughnut,
    Area,
    Scatter,
}

impl ChartKind {
    pub const ALL: [ChartKind; 8] = [
        ChartKind::Column,
        ChartKind::ColumnStacked,
        ChartKind::Bar,
        ChartKind::Line,
        ChartKind::Pie,
        ChartKind::Doughnut,
        ChartKind::Area,
        ChartKind::Scatter,
    ];

    /// Whether charts of this kind have axes.
    pub fn has_axes(self) -> bool {
        !matches!(self, ChartKind::Pie | ChartKind::Doughnut)
    }

    /// The kind a chart is, when it is one of the eight: one plot of a
    /// kind the window can make. Others (percent stacked, several plots,
    /// stacked bars) are `None`.
    pub fn of(chart: &Chart) -> Option<ChartKind> {
        let [plot] = chart.plots.as_slice() else {
            return None;
        };
        Some(match plot.kind {
            PlotKind::Bar {
                horizontal: false,
                grouping: Grouping::Clustered,
                ..
            } => ChartKind::Column,
            PlotKind::Bar {
                horizontal: false,
                grouping: Grouping::Stacked,
                ..
            } => ChartKind::ColumnStacked,
            PlotKind::Bar {
                horizontal: true,
                grouping: Grouping::Clustered,
                ..
            } => ChartKind::Bar,
            PlotKind::Line {
                grouping: Grouping::Clustered,
            } => ChartKind::Line,
            PlotKind::Area {
                grouping: Grouping::Clustered,
            } => ChartKind::Area,
            PlotKind::Pie { hole: None, .. } => ChartKind::Pie,
            PlotKind::Pie { hole: Some(_), .. } => ChartKind::Doughnut,
            PlotKind::Scatter => ChartKind::Scatter,
            _ => return None,
        })
    }

    fn plot_kind(self) -> PlotKind {
        match self {
            ChartKind::Column => PlotKind::Bar {
                horizontal: false,
                grouping: Grouping::Clustered,
                gap: 219.0,
                overlap: -27.0,
            },
            ChartKind::ColumnStacked => PlotKind::Bar {
                horizontal: false,
                grouping: Grouping::Stacked,
                gap: 150.0,
                overlap: 100.0,
            },
            ChartKind::Bar => PlotKind::Bar {
                horizontal: true,
                grouping: Grouping::Clustered,
                gap: 182.0,
                overlap: -27.0,
            },
            ChartKind::Line => PlotKind::Line {
                grouping: Grouping::Clustered,
            },
            ChartKind::Pie => PlotKind::Pie {
                hole: None,
                first_angle: 0.0,
            },
            ChartKind::Doughnut => PlotKind::Pie {
                hole: Some(0.75),
                first_angle: 0.0,
            },
            ChartKind::Area => PlotKind::Area {
                grouping: Grouping::Clustered,
            },
            ChartKind::Scatter => PlotKind::Scatter,
        }
    }
}

/// Why a chart cannot be made or changed. The window explains each in the
/// interface language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChartError {
    /// Nothing to plot: the cells are empty.
    Empty,
    /// The cells hold no numbers.
    NoNumbers,
    /// More series than a chart holds.
    TooManySeries,
    /// The text is no range of cells (or more than one area).
    BadRange,
    /// The range names a sheet that is not in the workbook.
    UnknownSheet(String),
    /// A chart of the newer kind (waterfall, histogram ...): it can be
    /// moved, resized and deleted, not edited.
    NewStyle,
    /// A chart with parts Aster cannot write back (3-D, trend lines, error
    /// bars ...): the names of those parts.
    Parts(Vec<String>),
    /// The chart's cells do not form one block that can be named.
    Irregular,
    /// The chart has no axes (a pie).
    NoAxes,
}

/// Where a chart's data is: the sheet and the block, and whether its series
/// run along rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChartData {
    pub sheet: usize,
    pub range: CellRange,
    pub by_rows: bool,
}

/// What a title is asked to be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TitleSet {
    /// No title.
    Off,
    /// The automatic one: the series' name for one series, "Chart Title".
    Auto,
    Text(String),
}

/// Which axis a title is for, by how it lies on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AxisRole {
    Horizontal,
    Vertical,
}

/// How the series of a chart are coloured.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChartStyle {
    /// The theme's accent colours in turn, as Excel does by default.
    Colorful,
    /// The accents from the second one on.
    ColorfulShifted,
    /// Shades of the first, second, third, fourth, fifth and sixth accent.
    Mono(u8),
}

impl ChartStyle {
    pub const ALL: [ChartStyle; 8] = [
        ChartStyle::Colorful,
        ChartStyle::ColorfulShifted,
        ChartStyle::Mono(0),
        ChartStyle::Mono(1),
        ChartStyle::Mono(2),
        ChartStyle::Mono(3),
        ChartStyle::Mono(4),
        ChartStyle::Mono(5),
    ];
}

const X_AXIS: u32 = 500_000_001;
const Y_AXIS: u32 = 500_000_002;

/// `$A$1:$C$5`, or `$A$1` for one cell.
pub fn absolute(range: CellRange) -> String {
    let one = |at: CellRef| format!("${}${}", crate::address::column_name(at.col), at.row + 1);
    if range.first == range.last {
        one(range.first)
    } else {
        format!("{}:{}", one(range.first), one(range.last))
    }
}

/// `Sheet1!$A$1:$C$5` with the sheet's name quoted as a formula needs.
pub fn reference(sheet: &str, range: CellRange) -> String {
    format!("{}!{}", qualifier(sheet), absolute(range))
}

fn kind_of(value: &Value) -> Cell3 {
    match value {
        Value::Number(_) => Cell3::Number,
        Value::Empty => Cell3::Empty,
        _ => Cell3::Text,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cell3 {
    Empty,
    Number,
    Text,
}

/// What a block of cells holds on its first row and column, and in all.
struct Survey {
    corner: Cell3,
    /// First row without its corner cell: has text, and no numbers.
    row_text: bool,
    row_any: bool,
    /// First column without the corner.
    col_text: bool,
    col_any: bool,
}

impl Survey {
    fn of(sheet: &Sheet, range: CellRange) -> Self {
        let at = |row, col| {
            sheet
                .cell(CellRef::new(row, col))
                .map_or(Cell3::Empty, |c| kind_of(&c.value))
        };
        let first = range.first;
        let mut survey = Survey {
            corner: at(first.row, first.col),
            row_text: false,
            row_any: false,
            col_text: false,
            col_any: false,
        };
        // The first row and column only: bounded by the sheet's used part.
        let used = sheet.used_range().unwrap_or(range);
        let last_col = range.last.col.min(used.last.col);
        let last_row = range.last.row.min(used.last.row);
        let (mut text, mut number) = (false, false);
        for col in (first.col + 1)..=last_col {
            match at(first.row, col) {
                Cell3::Text => text = true,
                Cell3::Number => number = true,
                Cell3::Empty => {}
            }
        }
        survey.row_text = text && !number;
        survey.row_any = text || number;
        let (mut text, mut number) = (false, false);
        for row in (first.row + 1)..=last_row {
            match at(row, first.col) {
                Cell3::Text => text = true,
                Cell3::Number => number = true,
                Cell3::Empty => {}
            }
        }
        survey.col_text = text && !number;
        survey.col_any = text || number;
        survey
    }
}

/// How a block is read: whether its first row and column are labels, and
/// along which direction the series run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Layout {
    header_row: bool,
    label_col: bool,
    by_rows: bool,
}

fn layout(sheet: &Sheet, range: CellRange, forced: Option<bool>) -> Layout {
    let wide = range.cols() > 1;
    let tall = range.rows() > 1;
    let survey = Survey::of(sheet, range);
    let both_labelled = survey.corner == Cell3::Empty && survey.row_any && survey.col_any;
    let label_col = wide && tall && (survey.col_text || both_labelled) && survey.col_any;
    // A header row is text over data: not when the first row has a number
    // in it.
    let header_row = tall
        && (survey.row_text || both_labelled)
        && survey.row_any
        && (survey.corner != Cell3::Number);
    // A block of one row (or column) of text and numbers: a lone label
    // column in front of numbers is a name.
    let data_rows = range.rows() - u32::from(header_row);
    let data_cols = range.cols() - u32::from(label_col);
    let by_rows = forced.unwrap_or(data_cols > data_rows);
    Layout {
        header_row,
        label_col,
        by_rows,
    }
}

fn has_numbers(sheet: &Sheet, range: CellRange) -> bool {
    sheet
        .cells_in(range)
        .any(|(_, c)| matches!(c.value, Value::Number(_)))
}

fn series_for(sheet: &Sheet, range: CellRange, lay: Layout, scatter: bool) -> Vec<Series> {
    let name = sheet.name.as_str();
    let first = range.first;
    let data_first = CellRef::new(
        first.row + u32::from(lay.header_row),
        first.col + u32::from(lay.label_col),
    );
    if data_first.row > range.last.row || data_first.col > range.last.col {
        return Vec::new();
    }
    let cell = |at: CellRef| Some(cell_source(&reference(name, CellRange::single(at))));
    let line = |a: CellRef, b: CellRef| Some(cell_source(&reference(name, CellRange::new(a, b))));
    let mut out = Vec::new();
    if !lay.by_rows {
        let categories = lay.label_col.then(|| {
            line(
                CellRef::new(data_first.row, first.col),
                CellRef::new(range.last.row, first.col),
            )
        });
        let mut from = data_first.col;
        // A scatter chart takes a first column of numbers as x.
        let x = if scatter && !lay.label_col && range.last.col > data_first.col {
            from += 1;
            line(
                CellRef::new(data_first.row, data_first.col),
                CellRef::new(range.last.row, data_first.col),
            )
        } else {
            categories.flatten()
        };
        for col in from..=range.last.col {
            let values = CellRange::new(
                CellRef::new(data_first.row, col),
                CellRef::new(range.last.row, col),
            );
            if !has_numbers(sheet, values) {
                continue;
            }
            out.push(Series {
                name: lay
                    .header_row
                    .then(|| cell(CellRef::new(first.row, col)))
                    .flatten(),
                categories: x.clone(),
                values: Some(cell_source(&reference(name, values))),
                ..Series::default()
            });
        }
    } else {
        let categories = lay.header_row.then(|| {
            line(
                CellRef::new(first.row, data_first.col),
                CellRef::new(first.row, range.last.col),
            )
        });
        let mut from = data_first.row;
        let x = if scatter && !lay.header_row && range.last.row > data_first.row {
            from += 1;
            line(
                CellRef::new(data_first.row, data_first.col),
                CellRef::new(data_first.row, range.last.col),
            )
        } else {
            categories.flatten()
        };
        for row in from..=range.last.row {
            let values = CellRange::new(
                CellRef::new(row, data_first.col),
                CellRef::new(row, range.last.col),
            );
            if !has_numbers(sheet, values) {
                continue;
            }
            out.push(Series {
                name: lay
                    .label_col
                    .then(|| cell(CellRef::new(row, first.col)))
                    .flatten(),
                categories: x.clone(),
                values: Some(cell_source(&reference(name, values))),
                ..Series::default()
            });
        }
    }
    out
}

/// The block of cells that a selection stands for: a single cell is the
/// block of data around it; anything else is itself, cut to the part of the
/// sheet that has something in it.
pub fn data_block(sheet: &Sheet, selection: CellRange) -> Option<CellRange> {
    let block = if selection.first == selection.last {
        sheet.current_region(selection.first)
    } else {
        selection
    };
    let used = sheet.used_range()?;
    if block.first.row > used.last.row
        || block.first.col > used.last.col
        || block.last.row < used.first.row
        || block.last.col < used.first.col
    {
        return None;
    }
    Some(CellRange::new(
        block.first,
        CellRef::new(
            block.last.row.min(used.last.row),
            block.last.col.min(used.last.col),
        ),
    ))
}

/// The accents of a workbook's charts, for a new chart to start with:
/// those of the first chart that has any.
fn palette_of(book: &Workbook) -> Vec<Rgba> {
    book.sheets
        .iter()
        .flat_map(|s| s.pictures.iter())
        .filter_map(|p| p.chart.as_ref())
        .find(|c| !c.palette.is_empty())
        .map(|c| c.palette.clone())
        .unwrap_or_default()
}

fn plot_axes(kind: ChartKind) -> (Vec<ChartAxis>, Vec<u32>) {
    let axis = |id, kind, side, gridlines| ChartAxis {
        id,
        kind,
        side,
        deleted: false,
        reversed: false,
        min: None,
        max: None,
        major_unit: None,
        log_base: None,
        gridlines,
        title: None,
        format: None,
        labels: true,
    };
    match kind {
        ChartKind::Pie | ChartKind::Doughnut => (Vec::new(), Vec::new()),
        ChartKind::Bar => (
            vec![
                axis(X_AXIS, AxisKind::Category, AxisSide::Left, false),
                axis(Y_AXIS, AxisKind::Value, AxisSide::Bottom, true),
            ],
            vec![X_AXIS, Y_AXIS],
        ),
        ChartKind::Scatter => (
            vec![
                axis(X_AXIS, AxisKind::Value, AxisSide::Bottom, false),
                axis(Y_AXIS, AxisKind::Value, AxisSide::Left, true),
            ],
            vec![X_AXIS, Y_AXIS],
        ),
        _ => (
            vec![
                axis(X_AXIS, AxisKind::Category, AxisSide::Bottom, false),
                axis(Y_AXIS, AxisKind::Value, AxisSide::Left, true),
            ],
            vec![X_AXIS, Y_AXIS],
        ),
    }
}

/// A series with the look a chart of this kind gives it by default.
fn styled(mut series: Series, kind: ChartKind) -> Series {
    series.fill = None;
    series.line = None;
    series.line_width = None;
    series.no_line = false;
    series.no_fill = false;
    series.point_fills.clear();
    series.smooth = false;
    series.marker = match kind {
        ChartKind::Line => Marker {
            symbol: MarkerSymbol::Circle,
            size: Some(5.0 * 96.0 / 72.0),
            fill: None,
        },
        ChartKind::Scatter => {
            series.no_line = true;
            Marker {
                symbol: MarkerSymbol::Circle,
                size: Some(5.0 * 96.0 / 72.0),
                fill: None,
            }
        }
        _ => Marker {
            symbol: MarkerSymbol::None,
            size: None,
            fill: None,
        },
    };
    series
}

fn assemble(kind: ChartKind, mut series: Vec<Series>, palette: Vec<Rgba>) -> Chart {
    if matches!(kind, ChartKind::Pie) {
        series.truncate(1);
    }
    let many = series.len() > 1;
    let (axes, ids) = plot_axes(kind);
    let series: Vec<Series> = series.into_iter().map(|s| styled(s, kind)).collect();
    Chart {
        title: Some(String::new()),
        plots: vec![Plot {
            kind: kind.plot_kind(),
            series,
            axes: ids,
        }],
        axes,
        legend: (many || !kind.has_axes()).then_some(LegendPos::Bottom),
        background: None,
        plot_background: None,
        visible_only: true,
        palette,
        not_shown: Vec::new(),
        ex: None,
    }
}

impl Workbook {
    /// A chart of `kind` over the block `selection` stands for on sheet
    /// `sheet`. `by_rows` forces the direction of the series; `None` lets
    /// the shape of the data decide.
    pub fn make_chart(
        &self,
        sheet: usize,
        selection: CellRange,
        kind: ChartKind,
        by_rows: Option<bool>,
    ) -> Result<Chart, ChartError> {
        let target = self
            .sheets
            .get(sheet)
            .ok_or_else(|| ChartError::UnknownSheet(String::new()))?;
        let block = data_block(target, selection).ok_or(ChartError::Empty)?;
        let lay = layout(target, block, by_rows);
        let series = series_for(target, block, lay, kind == ChartKind::Scatter);
        if series.is_empty() {
            return Err(if target.cells_in(block).next().is_none() {
                ChartError::Empty
            } else {
                ChartError::NoNumbers
            });
        }
        if series.len() > MAX_SERIES {
            return Err(ChartError::TooManySeries);
        }
        Ok(assemble(kind, series, palette_of(self)))
    }

    /// Where a chart's data is, when its series are cells of one sheet
    /// laid out as [`Workbook::make_chart`] would: the block and the
    /// direction. `None` for a chart whose cells are scattered.
    pub fn chart_data(&self, chart: &Chart) -> Option<ChartData> {
        let mut areas: Vec<(String, CellRange)> = Vec::new();
        let mut direction: Option<bool> = None;
        let mut any = false;
        for plot in &chart.plots {
            for series in &plot.series {
                for (i, source) in [&series.name, &series.categories, &series.values]
                    .into_iter()
                    .enumerate()
                {
                    let Some(formula) = source.as_ref().and_then(|s| s.formula.as_deref()) else {
                        continue;
                    };
                    let found = parse_areas(formula);
                    if found.len() != 1 {
                        return None;
                    }
                    if i == 2 {
                        let (_, range) = &found[0];
                        let here = if range.rows() == 1 && range.cols() > 1 {
                            Some(true)
                        } else if range.cols() == 1 && range.rows() > 1 {
                            Some(false)
                        } else {
                            None
                        };
                        if let Some(here) = here {
                            if direction.is_some_and(|d| d != here) {
                                return None;
                            }
                            direction = Some(here);
                        }
                    }
                    any = true;
                    areas.extend(found);
                }
            }
        }
        if !any {
            return None;
        }
        let (name, first) = areas.first()?.clone();
        let mut range = first;
        for (other, r) in &areas {
            if other != &name {
                return None;
            }
            range = range.union(r);
        }
        let sheet = self
            .sheets
            .iter()
            .position(|s| s.name == name || s.name.eq_ignore_ascii_case(&name))?;
        Some(ChartData {
            sheet,
            range,
            by_rows: direction.unwrap_or(false),
        })
    }

    /// The range of a chart's data as the "Select Data" dialog writes it.
    pub fn chart_data_text(&self, chart: &Chart) -> Option<String> {
        let data = self.chart_data(chart)?;
        Some(reference(&self.sheets.get(data.sheet)?.name, data.range))
    }

    /// Whether a chart can be changed here, and if not why.
    pub fn check_editable(chart: &Chart) -> Result<(), ChartError> {
        if chart.ex.is_some() {
            return Err(ChartError::NewStyle);
        }
        if !chart.not_shown.is_empty() {
            return Err(ChartError::Parts(chart.not_shown.clone()));
        }
        Ok(())
    }

    /// The chart with its series made again from `data` and the way it is
    /// laid out, its kind, title, legend, labels and axis titles kept.
    fn remade(
        &self,
        chart: &Chart,
        sheet: usize,
        block: CellRange,
        by_rows: Option<bool>,
    ) -> Result<Chart, ChartError> {
        Self::check_editable(chart)?;
        let kind = ChartKind::of(chart);
        let target = self
            .sheets
            .get(sheet)
            .ok_or_else(|| ChartError::UnknownSheet(String::new()))?;
        let lay = layout(target, block, by_rows);
        let series = series_for(target, block, lay, kind == Some(ChartKind::Scatter));
        if series.is_empty() {
            return Err(if target.cells_in(block).next().is_none() {
                ChartError::Empty
            } else {
                ChartError::NoNumbers
            });
        }
        if series.len() > MAX_SERIES {
            return Err(ChartError::TooManySeries);
        }
        let mut out = chart.clone();
        // The looks of the old series carry over to the new ones in turn.
        let old: Vec<Series> = chart
            .plots
            .iter()
            .flat_map(|p| p.series.iter().cloned())
            .collect();
        let mut series = series;
        for (i, s) in series.iter_mut().enumerate() {
            if let Some(o) = old.get(i) {
                s.fill = o.fill;
                s.line = o.line;
                s.line_width = o.line_width;
                s.no_fill = o.no_fill;
                s.no_line = o.no_line;
                s.marker = o.marker;
                s.smooth = o.smooth;
                s.labels = o.labels;
                s.point_fills = o.point_fills.clone();
            } else if let Some(o) = old.last() {
                s.marker = o.marker;
                s.no_line = o.no_line;
                s.labels = o.labels;
                s.smooth = o.smooth;
            }
        }
        match out.plots.first_mut() {
            Some(plot) => {
                if matches!(plot.kind, PlotKind::Pie { hole: None, .. }) {
                    series.truncate(1);
                }
                plot.series = series;
                out.plots.truncate(1);
            }
            None => return Err(ChartError::Irregular),
        }
        Ok(out)
    }

    /// The chart with its rows and columns switched: the series that ran
    /// down columns run along rows and the other way round.
    pub fn switch_chart_rows_columns(&self, chart: &Chart) -> Result<Chart, ChartError> {
        Self::check_editable(chart)?;
        let data = self.chart_data(chart).ok_or(ChartError::Irregular)?;
        self.remade(chart, data.sheet, data.range, Some(!data.by_rows))
    }

    /// The chart over the range `text` writes (`Sheet1!$A$1:$D$5`, or
    /// `A1:D5` on `host`, the sheet the chart is on), laid out by the shape
    /// of the data.
    pub fn set_chart_data(
        &self,
        chart: &Chart,
        host: usize,
        text: &str,
    ) -> Result<Chart, ChartError> {
        Self::check_editable(chart)?;
        let text = text.trim();
        if text.is_empty() || text.contains(',') && !text.contains('\'') && text.contains(':') {
            return Err(ChartError::BadRange);
        }
        let (name, range) = parse_range(text).ok_or(ChartError::BadRange)?;
        if range.last.row >= MAX_ROWS || range.last.col >= MAX_COLUMNS {
            return Err(ChartError::BadRange);
        }
        let sheet = match name {
            Some(name) => self
                .sheets
                .iter()
                .position(|s| s.name == name || s.name.eq_ignore_ascii_case(&name))
                .ok_or(ChartError::UnknownSheet(name))?,
            None => host,
        };
        self.remade(chart, sheet, range, None)
    }
}

/// The titles of a chart's first axis (its categories, or x) and its
/// value axis (or y).
fn axis_titles(chart: &Chart) -> (Option<String>, Option<String>) {
    let first = chart
        .axes
        .iter()
        .position(|a| matches!(a.kind, AxisKind::Category | AxisKind::Date))
        .or(if chart.axes.is_empty() { None } else { Some(0) });
    let Some(first) = first else {
        return (None, None);
    };
    let second = chart
        .axes
        .iter()
        .enumerate()
        .find(|(i, a)| *i != first && a.kind == AxisKind::Value)
        .map(|(_, a)| a);
    (
        chart.axes[first].title.clone(),
        second.and_then(|a| a.title.clone()),
    )
}

/// The chart changed to `kind`: the same series, in a plot of the new kind
/// with its axes. The title, the legend, the labels and the titles of the
/// axes stay.
pub fn set_kind(chart: &Chart, kind: ChartKind) -> Result<Chart, ChartError> {
    Workbook::check_editable(chart)?;
    let series: Vec<Series> = chart
        .plots
        .iter()
        .flat_map(|p| p.series.iter().cloned())
        .collect();
    let labels: Vec<Labels> = series.iter().map(|s| s.labels).collect();
    let mut out = assemble(kind, series, chart.palette.clone());
    out.title = chart.title.clone();
    out.legend = chart.legend;
    out.background = chart.background;
    out.plot_background = chart.plot_background;
    out.visible_only = chart.visible_only;
    if let Some(plot) = out.plots.first_mut() {
        for (s, l) in plot.series.iter_mut().zip(labels) {
            s.labels = l;
        }
    }
    let (first, second) = axis_titles(chart);
    if let Some(axis) = out.axes.get_mut(0) {
        axis.title = first;
    }
    if let Some(axis) = out.axes.get_mut(1) {
        axis.title = second;
    }
    Ok(out)
}

/// The chart with its title set as asked.
pub fn set_title(chart: &Chart, title: &TitleSet) -> Result<Chart, ChartError> {
    Workbook::check_editable(chart)?;
    let mut out = chart.clone();
    out.title = match title {
        TitleSet::Off => None,
        TitleSet::Auto => Some(String::new()),
        TitleSet::Text(text) => Some(text.trim().to_owned()),
    };
    Ok(out)
}

/// The chart with its legend at `position`, or none.
pub fn set_legend(chart: &Chart, position: Option<LegendPos>) -> Result<Chart, ChartError> {
    Workbook::check_editable(chart)?;
    let mut out = chart.clone();
    out.legend = position;
    Ok(out)
}

/// The chart with value labels on every series, or none shown.
pub fn set_data_labels(chart: &Chart, on: bool) -> Result<Chart, ChartError> {
    Workbook::check_editable(chart)?;
    let mut out = chart.clone();
    for plot in &mut out.plots {
        for series in &mut plot.series {
            series.labels = if on {
                Labels {
                    value: true,
                    ..Labels::default()
                }
            } else {
                Labels::default()
            };
        }
    }
    Ok(out)
}

/// Whether any series shows labels.
pub fn has_data_labels(chart: &Chart) -> bool {
    chart
        .plots
        .iter()
        .flat_map(|p| p.series.iter())
        .any(|s| s.labels.value || s.labels.percent || s.labels.category)
}

/// The chart with the title of its horizontal or vertical axis set (or
/// taken away with `None`). A chart with no axes refuses.
pub fn set_axis_title(
    chart: &Chart,
    role: AxisRole,
    text: Option<&str>,
) -> Result<Chart, ChartError> {
    Workbook::check_editable(chart)?;
    let mut out = chart.clone();
    let wanted = |side: AxisSide| match role {
        AxisRole::Horizontal => matches!(side, AxisSide::Bottom | AxisSide::Top),
        AxisRole::Vertical => matches!(side, AxisSide::Left | AxisSide::Right),
    };
    let first = out.axes.iter().position(|a| wanted(a.side));
    let Some(first) = first else {
        return Err(ChartError::NoAxes);
    };
    let text = text.map(str::trim).filter(|t| !t.is_empty());
    out.axes[first].title = text.map(str::to_owned);
    Ok(out)
}

/// The title of the axis at `role`, if the chart has one there.
pub fn axis_title(chart: &Chart, role: AxisRole) -> Option<&str> {
    chart
        .axes
        .iter()
        .find(|a| match role {
            AxisRole::Horizontal => matches!(a.side, AxisSide::Bottom | AxisSide::Top),
            AxisRole::Vertical => matches!(a.side, AxisSide::Left | AxisSide::Right),
        })
        .and_then(|a| a.title.as_deref())
}

/// Whether the chart has an axis to give a title to at `role`.
pub fn has_axis(chart: &Chart, role: AxisRole) -> bool {
    chart.axes.iter().any(|a| match role {
        AxisRole::Horizontal => matches!(a.side, AxisSide::Bottom | AxisSide::Top),
        AxisRole::Vertical => matches!(a.side, AxisSide::Left | AxisSide::Right),
    })
}

/// A shade of `base`: `share` of the way to white (positive) or black
/// (negative).
fn shade(base: Rgba, share: f64) -> Rgba {
    let to = if share >= 0.0 { 255.0 } else { 0.0 };
    let share = share.abs();
    let channel = |i: usize| {
        (f64::from(base[i]) * (1.0 - share) + to * share)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    [channel(0), channel(1), channel(2), 0xff]
}

/// The chart coloured as `style` says. `Colorful` gives the series back to
/// the theme (no colour of their own).
pub fn set_style(chart: &Chart, style: ChartStyle) -> Result<Chart, ChartError> {
    Workbook::check_editable(chart)?;
    let mut out = chart.clone();
    let accents: Vec<Rgba> = if chart.palette.is_empty() {
        (0..6).map(|i| crate::chart::palette(&[], i)).collect()
    } else {
        chart.palette.clone()
    };
    let total: usize = out.plots.iter().map(|p| p.series.len()).sum();
    let mut index = 0usize;
    for plot in &mut out.plots {
        let line_like = matches!(plot.kind, PlotKind::Line { .. } | PlotKind::Scatter);
        let pie = matches!(plot.kind, PlotKind::Pie { .. });
        for series in &mut plot.series {
            let colour: Option<Rgba> = match style {
                ChartStyle::Colorful => None,
                ChartStyle::ColorfulShifted => Some(accents[(index + 1) % accents.len().max(1)]),
                ChartStyle::Mono(n) => {
                    let base = accents[usize::from(n) % accents.len().max(1)];
                    // From dark to light across the series.
                    let share = if total <= 1 {
                        0.0
                    } else {
                        -0.4 + 0.9 * index as f64 / (total - 1) as f64
                    };
                    Some(shade(base, share))
                }
            };
            series.point_fills.clear();
            if pie {
                // Slices take colours one by one.
                if let Some(first) = colour {
                    let slices = 12usize;
                    for i in 0..slices {
                        let c = match style {
                            ChartStyle::Mono(n) => shade(
                                accents[usize::from(n) % accents.len().max(1)],
                                -0.4 + 0.9 * i as f64 / (slices - 1) as f64,
                            ),
                            _ => accents[(i + 1) % accents.len().max(1)],
                        };
                        series.point_fills.push((i, c));
                    }
                    let _ = first;
                }
            } else if line_like {
                series.line = colour;
                series.fill = None;
                series.marker.fill = colour;
            } else {
                series.fill = colour;
                series.line = None;
            }
            index += 1;
        }
    }
    Ok(out)
}

/// A chart held by an `Arc`, for the model's pictures.
pub fn shared(chart: Chart) -> Arc<Chart> {
    Arc::new(chart)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chart::Source;
    use crate::model::{Cell, SheetBuilder, SheetKind};

    fn text(s: &str) -> Value {
        Value::Text(s.into())
    }

    /// A1 empty; B1:C1 names; A2:A5 months; B2:C5 numbers.
    fn book() -> Workbook {
        let mut sheet = SheetBuilder::new("数据", SheetKind::Worksheet);
        sheet.push(0, Cell::new(1, text("销售")));
        sheet.push(0, Cell::new(2, text("成本")));
        for (i, m) in ["一", "二", "三", "四"].iter().enumerate() {
            let row = i as u32 + 1;
            sheet.push(row, Cell::new(0, text(m)));
            sheet.push(row, Cell::new(1, Value::Number(f64::from(row) * 10.0)));
            sheet.push(row, Cell::new(2, Value::Number(f64::from(row) * 4.0)));
        }
        Workbook {
            sheets: vec![sheet.finish()],
            ..Workbook::default()
        }
    }

    fn series_refs(chart: &Chart) -> Vec<(Option<String>, Option<String>, Option<String>)> {
        chart.plots[0]
            .series
            .iter()
            .map(|s| {
                let f = |x: &Option<Source>| x.as_ref().and_then(|s| s.formula.clone());
                (f(&s.name), f(&s.categories), f(&s.values))
            })
            .collect()
    }

    #[test]
    fn a_header_row_and_a_text_column_make_named_series_over_categories() {
        let b = book();
        let c = b
            .make_chart(
                0,
                CellRange::parse("A1:C5").unwrap(),
                ChartKind::Column,
                None,
            )
            .unwrap();
        assert_eq!(
            series_refs(&c),
            vec![
                (
                    Some("数据!$B$1".into()),
                    Some("数据!$A$2:$A$5".into()),
                    Some("数据!$B$2:$B$5".into())
                ),
                (
                    Some("数据!$C$1".into()),
                    Some("数据!$A$2:$A$5".into()),
                    Some("数据!$C$2:$C$5".into())
                ),
            ]
        );
        assert_eq!(c.title.as_deref(), Some(""));
        assert_eq!(c.legend, Some(LegendPos::Bottom));
        assert_eq!(c.axes.len(), 2);
    }

    #[test]
    fn a_single_cell_stands_for_the_data_around_it() {
        let b = book();
        let one = b
            .make_chart(
                0,
                CellRange::single(CellRef::new(2, 1)),
                ChartKind::Line,
                None,
            )
            .unwrap();
        let all = b
            .make_chart(0, CellRange::parse("A1:C5").unwrap(), ChartKind::Line, None)
            .unwrap();
        assert_eq!(series_refs(&one), series_refs(&all));
        assert_eq!(one.plots[0].series[0].marker.symbol, MarkerSymbol::Circle);
    }

    #[test]
    fn more_columns_than_rows_run_the_series_along_rows() {
        let mut sheet = SheetBuilder::new("S", SheetKind::Worksheet);
        sheet.push(0, Cell::new(1, text("Q1")));
        sheet.push(0, Cell::new(2, text("Q2")));
        sheet.push(0, Cell::new(3, text("Q3")));
        sheet.push(1, Cell::new(0, text("北")));
        sheet.push(2, Cell::new(0, text("南")));
        for r in 1..=2 {
            for c in 1..=3 {
                sheet.push(r, Cell::new(c, Value::Number(f64::from(r * c))));
            }
        }
        let b = Workbook {
            sheets: vec![sheet.finish()],
            ..Workbook::default()
        };
        let c = b
            .make_chart(
                0,
                CellRange::parse("A1:D3").unwrap(),
                ChartKind::Column,
                None,
            )
            .unwrap();
        assert_eq!(
            series_refs(&c),
            vec![
                (
                    Some("S!$A$2".into()),
                    Some("S!$B$1:$D$1".into()),
                    Some("S!$B$2:$D$2".into())
                ),
                (
                    Some("S!$A$3".into()),
                    Some("S!$B$1:$D$1".into()),
                    Some("S!$B$3:$D$3".into())
                ),
            ]
        );
        // Switching puts them down columns again.
        let back = b.switch_chart_rows_columns(&c).unwrap();
        assert_eq!(back.plots[0].series.len(), 3);
        assert_eq!(
            series_refs(&back)[0],
            (
                Some("S!$B$1".into()),
                Some("S!$A$2:$A$3".into()),
                Some("S!$B$2:$B$3".into())
            )
        );
    }

    #[test]
    fn numbers_only_have_no_names_or_categories() {
        let mut sheet = SheetBuilder::new("N", SheetKind::Worksheet);
        for r in 0..3 {
            for c in 0..2 {
                sheet.push(r, Cell::new(c, Value::Number(f64::from(r + c))));
            }
        }
        let b = Workbook {
            sheets: vec![sheet.finish()],
            ..Workbook::default()
        };
        let col = b
            .make_chart(0, CellRange::parse("A1:B3").unwrap(), ChartKind::Area, None)
            .unwrap();
        assert_eq!(
            series_refs(&col),
            vec![
                (None, None, Some("N!$A$1:$A$3".into())),
                (None, None, Some("N!$B$1:$B$3".into())),
            ]
        );
        // A scatter chart takes the first column as x.
        let sc = b
            .make_chart(
                0,
                CellRange::parse("A1:B3").unwrap(),
                ChartKind::Scatter,
                None,
            )
            .unwrap();
        assert_eq!(
            series_refs(&sc),
            vec![(None, Some("N!$A$1:$A$3".into()), Some("N!$B$1:$B$3".into()))]
        );
        assert_eq!(sc.axes[0].kind, AxisKind::Value);
        assert!(sc.plots[0].series[0].no_line);
    }

    #[test]
    fn a_pie_has_one_series_and_a_legend_and_no_axes() {
        let b = book();
        let c = b
            .make_chart(0, CellRange::parse("A1:C5").unwrap(), ChartKind::Pie, None)
            .unwrap();
        assert_eq!(c.plots[0].series.len(), 1);
        assert!(c.axes.is_empty());
        assert_eq!(c.legend, Some(LegendPos::Bottom));
    }

    #[test]
    fn text_only_and_empty_ranges_are_refused() {
        let b = book();
        assert_eq!(
            b.make_chart(
                0,
                CellRange::parse("A1:A5").unwrap(),
                ChartKind::Column,
                None
            ),
            Err(ChartError::NoNumbers)
        );
        assert_eq!(
            b.make_chart(
                0,
                CellRange::parse("H20:J30").unwrap(),
                ChartKind::Column,
                None
            ),
            Err(ChartError::Empty)
        );
    }

    #[test]
    fn the_data_of_a_chart_is_found_and_written_back() {
        let b = book();
        let c = b
            .make_chart(
                0,
                CellRange::parse("A1:C5").unwrap(),
                ChartKind::Column,
                None,
            )
            .unwrap();
        let data = b.chart_data(&c).unwrap();
        assert_eq!(data.range, CellRange::parse("A1:C5").unwrap());
        assert!(!data.by_rows);
        assert_eq!(b.chart_data_text(&c).as_deref(), Some("数据!$A$1:$C$5"));
        // Choosing a narrower range keeps the looks.
        let mut styled = c.clone();
        styled.plots[0].series[0].fill = Some([1, 2, 3, 255]);
        let narrower = b.set_chart_data(&styled, 0, "A1:B5").unwrap();
        assert_eq!(narrower.plots[0].series.len(), 1);
        assert_eq!(narrower.plots[0].series[0].fill, Some([1, 2, 3, 255]));
        assert_eq!(
            b.set_chart_data(&c, 0, "数据!A1:Z"),
            Err(ChartError::BadRange)
        );
        assert_eq!(
            b.set_chart_data(&c, 0, "Nope!A1:B2"),
            Err(ChartError::UnknownSheet("Nope".into()))
        );
        assert_eq!(b.set_chart_data(&c, 0, "hello"), Err(ChartError::BadRange));
        assert_eq!(b.set_chart_data(&c, 0, ""), Err(ChartError::BadRange));
        assert_eq!(b.set_chart_data(&c, 0, "A1:A5"), Err(ChartError::NoNumbers));
    }

    #[test]
    fn changing_the_type_keeps_the_series_title_and_axis_titles() {
        let b = book();
        let c = b
            .make_chart(
                0,
                CellRange::parse("A1:C5").unwrap(),
                ChartKind::Column,
                None,
            )
            .unwrap();
        let c = set_title(&c, &TitleSet::Text("年度".into())).unwrap();
        let c = set_axis_title(&c, AxisRole::Horizontal, Some("月")).unwrap();
        let c = set_axis_title(&c, AxisRole::Vertical, Some("元")).unwrap();
        let line = set_kind(&c, ChartKind::Line).unwrap();
        assert_eq!(ChartKind::of(&line), Some(ChartKind::Line));
        assert_eq!(line.title.as_deref(), Some("年度"));
        assert_eq!(axis_title(&line, AxisRole::Horizontal), Some("月"));
        assert_eq!(axis_title(&line, AxisRole::Vertical), Some("元"));
        assert_eq!(line.plots[0].series.len(), 2);
        let pie = set_kind(&line, ChartKind::Pie).unwrap();
        assert_eq!(pie.plots[0].series.len(), 1);
        assert!(pie.axes.is_empty());
        assert_eq!(
            set_axis_title(&pie, AxisRole::Vertical, Some("x")),
            Err(ChartError::NoAxes)
        );
        // A bar chart lies its category axis down the left.
        let bar = set_kind(&c, ChartKind::Bar).unwrap();
        assert_eq!(axis_title(&bar, AxisRole::Vertical), Some("月"));
        assert_eq!(axis_title(&bar, AxisRole::Horizontal), Some("元"));
        let back = set_kind(&bar, ChartKind::Column).unwrap();
        assert_eq!(axis_title(&back, AxisRole::Horizontal), Some("月"));
        for k in ChartKind::ALL {
            let made = set_kind(&c, k).unwrap();
            assert_eq!(ChartKind::of(&made), Some(k), "{k:?}");
        }
    }

    #[test]
    fn legend_labels_and_styles_are_set() {
        let b = book();
        let c = b
            .make_chart(
                0,
                CellRange::parse("A1:C5").unwrap(),
                ChartKind::Column,
                None,
            )
            .unwrap();
        let c = set_legend(&c, None).unwrap();
        assert_eq!(c.legend, None);
        let c = set_legend(&c, Some(LegendPos::Top)).unwrap();
        assert_eq!(c.legend, Some(LegendPos::Top));
        assert!(!has_data_labels(&c));
        let c = set_data_labels(&c, true).unwrap();
        assert!(has_data_labels(&c));
        assert!(c.plots[0].series.iter().all(|s| s.labels.value));
        let c = set_data_labels(&c, false).unwrap();
        assert!(!has_data_labels(&c));
        let mono = set_style(&c, ChartStyle::Mono(1)).unwrap();
        let f0 = mono.plots[0].series[0].fill.unwrap();
        let f1 = mono.plots[0].series[1].fill.unwrap();
        assert_ne!(f0, f1);
        let colourful = set_style(&mono, ChartStyle::Colorful).unwrap();
        assert!(colourful.plots[0].series.iter().all(|s| s.fill.is_none()));
        let off = set_title(&c, &TitleSet::Off).unwrap();
        assert_eq!(off.title, None);
        let auto = set_title(&off, &TitleSet::Auto).unwrap();
        assert_eq!(auto.title.as_deref(), Some(""));
    }

    #[test]
    fn new_style_charts_and_charts_with_unwritable_parts_are_not_edited() {
        let b = book();
        let mut c = b
            .make_chart(
                0,
                CellRange::parse("A1:C5").unwrap(),
                ChartKind::Column,
                None,
            )
            .unwrap();
        c.not_shown.push("trend line".into());
        assert_eq!(
            set_title(&c, &TitleSet::Off),
            Err(ChartError::Parts(vec!["trend line".into()]))
        );
        c.not_shown.clear();
        c.ex = Some(Arc::new(crate::chartex::ExChart::new(
            crate::chartex::ExKind::Waterfall,
        )));
        assert_eq!(set_legend(&c, None), Err(ChartError::NewStyle));
    }

    #[test]
    fn a_chart_follows_inserted_and_deleted_lines_and_renamed_sheets() {
        use crate::model::{Anchor, Picture, Placement};
        use crate::structure::Lines;
        let mut b = book();
        let chart = b
            .make_chart(
                0,
                CellRange::parse("A1:C5").unwrap(),
                ChartKind::Column,
                None,
            )
            .unwrap();
        let place = Placement::OneCell {
            from: Anchor::default(),
            width: 100.0,
            height: 100.0,
        };
        b.sheets[0].pictures.push(Picture::new(
            place,
            None,
            "Chart 1".into(),
            Some(Arc::new(chart)),
        ));
        let rows = |insert, at, count| Lines {
            columns: false,
            at,
            count,
            insert,
        };
        b.restructure(0, &rows(true, 0, 2));
        let c = b.sheets[0].pictures[0].chart.clone().unwrap();
        assert_eq!(b.chart_data_text(&c).as_deref(), Some("数据!$A$3:$C$7"));
        assert_eq!(
            series_refs(&c)[0].0.as_deref(),
            Some("数据!$B$3"),
            "the name follows its cell"
        );
        // Deleting a row inside shrinks the range; deleting the header
        // makes its reference an error.
        b.restructure(0, &rows(false, 4, 1));
        let c = b.sheets[0].pictures[0].chart.clone().unwrap();
        assert_eq!(series_refs(&c)[0].2.as_deref(), Some("数据!$B$4:$B$6"));
        b.restructure(0, &rows(false, 2, 1));
        let c = b.sheets[0].pictures[0].chart.clone().unwrap();
        assert_eq!(series_refs(&c)[0].0.as_deref(), Some("#REF!"));
        // Columns too.
        let cols = Lines {
            columns: true,
            at: 0,
            count: 1,
            insert: true,
        };
        b.restructure(0, &cols);
        let c = b.sheets[0].pictures[0].chart.clone().unwrap();
        assert_eq!(series_refs(&c)[0].2.as_deref(), Some("数据!$C$3:$C$5"));
        // Renaming the sheet.
        b.sheets[0].pictures[0].chart = Some(Arc::new({
            let mut c = (*c).clone();
            c.retarget("数据", Some("Data 1"));
            c
        }));
        let c = b.sheets[0].pictures[0].chart.clone().unwrap();
        assert_eq!(series_refs(&c)[0].2.as_deref(), Some("'Data 1'!$C$3:$C$5"));
    }
}
