//! `format_cells`: the look of cells, their size and merging, and clearing,
//! through the commands the toolbar and the Format Cells dialog use. One
//! undo step for the whole call.

use std::sync::Arc;

use aster_sheets::restyle::{Edges, Patch};
use aster_sheets::{CellRange, Change, Format, HAlign, Line, LineStyle, StyleEdit, VAlign};
use serde_json::{Map, Value};

use super::args::{self, Span};
use super::scene::{self, Scene};
use crate::office::ClearKind;
use crate::office::SheetTab;

pub(super) fn run(tab: &mut SheetTab, args_: &Value) -> Result<(String, Vec<Change>), String> {
    let sheet = super::sheet_index(tab, args_)?;
    let target = args::target(args_, "range")?;
    let mut scene = scene::begin(tab, sheet)?;
    let range = target.range;
    // Everything is checked before anything changes.
    let plan = Plan::read(args_, target)?;
    scene::aim_at(tab, sheet, target);

    if let Some(kind) = plan.clear {
        scene.changes.extend(tab.clear(kind));
    }
    for edit in &plan.edits {
        scene.changes.extend(tab.format(edit));
    }
    if let Some((border, line)) = plan.border {
        borders(tab, &mut scene, range, border, line);
        scene::aim_at(tab, sheet, target);
    }
    match plan.merge {
        Some(true) => scene.changes.extend(tab.merge_with(false)),
        Some(false) => tab.unmerge_in(sheet, range),
        None => {}
    }
    if let Some(chars) = plan.column_width {
        tab.set_selected_size(true, chars)
            .map_err(|_| "too many columns for one call".to_owned())?;
    }
    if let Some(points) = plan.row_height {
        tab.set_selected_size(false, points)
            .map_err(|_| "too many rows for one call".to_owned())?;
    }
    if let Some((columns, rows)) = plan.autofit {
        let (c0, c1) = (range.first.col, range.last.col);
        let (r0, r1) = (range.first.row, range.last.row);
        if columns {
            tab.autofit(true, c0, c1)
                .map_err(|_| "too many columns for one call".to_owned())?;
        }
        if rows {
            tab.autofit(false, r0, r1)
                .map_err(|_| "too many rows for one call".to_owned())?;
        }
    }
    let mut extra = Map::new();
    extra.insert("range".into(), Value::from(range.to_string()));
    scene::finish(tab, scene, extra)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Border {
    Outline,
    Inside,
    All,
    None,
    Top,
    Bottom,
    Left,
    Right,
}

struct Plan {
    clear: Option<ClearKind>,
    edits: Vec<StyleEdit>,
    border: Option<(Border, Option<Line>)>,
    merge: Option<bool>,
    column_width: Option<f64>,
    row_height: Option<f64>,
    /// Columns, rows.
    autofit: Option<(bool, bool)>,
}

impl Plan {
    fn read(a: &Value, target: args::Target) -> Result<Plan, String> {
        let mut edits = Vec::new();
        let cells = target.span == Span::Cells;
        if let Some(code) = args::text_or_empty(a, "number_format")? {
            let code = if code.is_empty() { "General" } else { code };
            let id = aster_sheets::numfmt::builtin_id(code)
                .unwrap_or(aster_sheets::style::UNNUMBERED_FORMAT);
            let format = if id == aster_sheets::style::UNNUMBERED_FORMAT {
                Format::parse(code)
            } else {
                Format::builtin(id)
            };
            edits.push(StyleEdit::Format(id, Arc::new(format)));
        }
        for (name, make) in [
            ("bold", StyleEdit::Bold as fn(bool) -> StyleEdit),
            ("italic", StyleEdit::Italic),
            ("underline", StyleEdit::Underline),
            ("strike", StyleEdit::Strike),
            ("wrap", StyleEdit::Wrap),
        ] {
            if let Some(on) = args::flag(a, name)? {
                edits.push(make(on));
            }
        }
        if let Some(size) = args::number(a, "font_size")? {
            if !(1.0..=409.0).contains(&size) {
                return Err("`font_size` must be from 1 to 409 points".to_owned());
            }
            edits.push(StyleEdit::Size(size as f32));
        }
        if let Some(name) = args::text(a, "font") {
            edits.push(StyleEdit::FontName(Some(Arc::from(name))));
        }
        if let Some(color) = args::text(a, "font_color") {
            edits.push(StyleEdit::FontColor(args::colour(color)?));
        }
        if let Some(color) = args::text(a, "fill") {
            edits.push(StyleEdit::Fill(args::colour(color)?));
        }
        if let Some(align) = args::word(a, "align", &["general", "left", "center", "right"])? {
            edits.push(StyleEdit::Align(
                match align.to_ascii_lowercase().as_str() {
                    "left" => Some(HAlign::Left),
                    "center" => Some(HAlign::Center),
                    "right" => Some(HAlign::Right),
                    _ => None,
                },
            ));
        }
        let mut patch = Patch::default();
        if let Some(v) = args::word(a, "valign", &["top", "center", "bottom"])? {
            patch.valign = Some(match v.to_ascii_lowercase().as_str() {
                "top" => VAlign::Top,
                "center" => VAlign::Center,
                _ => VAlign::Bottom,
            });
        }
        if let Some(n) = args::integer(a, "indent", 0, 15)? {
            patch.indent = Some(n as u8);
        }
        if let Some(n) = args::integer(a, "rotation", -90, 90)? {
            patch.rotation = Some((n as i16, false));
        }
        if !patch.is_empty() {
            edits.push(StyleEdit::Patch(Box::new(patch)));
        }

        let border = match args::word(
            a,
            "border",
            &[
                "outline", "inside", "all", "none", "top", "bottom", "left", "right",
            ],
        )? {
            None => None,
            Some(word) => {
                if !cells {
                    return Err("`border` needs cells like B2:D9, not whole columns or rows".into());
                }
                let which = match word.to_ascii_lowercase().as_str() {
                    "outline" => Border::Outline,
                    "inside" => Border::Inside,
                    "all" => Border::All,
                    "none" => Border::None,
                    "top" => Border::Top,
                    "bottom" => Border::Bottom,
                    "left" => Border::Left,
                    _ => Border::Right,
                };
                let style = match args::word(
                    a,
                    "border_style",
                    &[
                        "thin", "medium", "thick", "double", "dashed", "dotted", "hair",
                    ],
                )?
                .map(str::to_ascii_lowercase)
                .as_deref()
                {
                    Some("medium") => LineStyle::Medium,
                    Some("thick") => LineStyle::Thick,
                    Some("double") => LineStyle::Double,
                    Some("dashed") => LineStyle::Dashed,
                    Some("dotted") => LineStyle::Dotted,
                    Some("hair") => LineStyle::Hair,
                    _ => LineStyle::Thin,
                };
                let color = match args::text(a, "border_color") {
                    Some(text) => args::colour(text)?,
                    None => None,
                };
                Some((
                    which,
                    (which != Border::None).then_some(Line { style, color }),
                ))
            }
        };
        let merge = match args::word(a, "merge", &["merge", "unmerge"])? {
            Some(w) if w.eq_ignore_ascii_case("merge") => Some(true),
            Some(_) => Some(false),
            None => None,
        };
        if merge == Some(true) && !cells {
            return Err("`merge` needs cells like B2:D9, not whole columns or rows".into());
        }
        let column_width = args::number(a, "column_width")?;
        if let Some(w) = column_width {
            if target.span == Span::Rows {
                return Err("`column_width` needs columns or cells".into());
            }
            if !(0.0..=255.0).contains(&w) {
                return Err("`column_width` is in characters, from 0 to 255".into());
            }
        }
        let row_height = args::number(a, "row_height")?;
        if let Some(h) = row_height {
            if target.span == Span::Columns {
                return Err("`row_height` needs rows or cells".into());
            }
            if !(0.0..=409.5).contains(&h) {
                return Err("`row_height` is in points, from 0 to 409.5".into());
            }
        }
        let autofit = match args::word(a, "autofit", &["columns", "rows", "both"])? {
            None => None,
            Some(w) => {
                let w = w.to_ascii_lowercase();
                let wants = (w != "rows", w != "columns");
                if (wants.0 && target.span == Span::Rows)
                    || (wants.1 && target.span == Span::Columns)
                {
                    return Err("`autofit` does not fit what the range names".into());
                }
                Some(wants)
            }
        };
        let clear = args::word(a, "clear", &["all", "formats", "contents", "comments"])?.map(|w| {
            match w.to_ascii_lowercase().as_str() {
                "all" => ClearKind::All,
                "formats" => ClearKind::Formats,
                "contents" => ClearKind::Contents,
                _ => ClearKind::Comments,
            }
        });
        let plan = Plan {
            clear,
            edits,
            border,
            merge,
            column_width,
            row_height,
            autofit,
        };
        if plan.is_empty() {
            return Err(
                "nothing to do: give at least one of number_format, bold, italic, underline, strike, font_size, font, font_color, fill, align, valign, wrap, indent, rotation, border, merge, column_width, row_height, autofit, clear".to_owned(),
            );
        }
        Ok(plan)
    }

    fn is_empty(&self) -> bool {
        self.clear.is_none()
            && self.edits.is_empty()
            && self.border.is_none()
            && self.merge.is_none()
            && self.column_width.is_none()
            && self.row_height.is_none()
            && self.autofit.is_none()
    }
}

/// Lines on `range` as Excel's border menu draws them: each is a format
/// change on the cells at the edge it names.
fn borders(
    tab: &mut SheetTab,
    scene: &mut Scene,
    range: CellRange,
    which: Border,
    line: Option<Line>,
) {
    let sheet = scene.sheet;
    let (r0, r1, c0, c1) = (
        range.first.row,
        range.last.row,
        range.first.col,
        range.last.col,
    );
    let part =
        |r0: u32, r1: u32, c0: u32, c1: u32| CellRange::new(scene::at(r0, c0), scene::at(r1, c1));
    let mut apply = |tab: &mut SheetTab, area: CellRange, edges: Edges| {
        scene::aim(tab, sheet, area);
        scene.changes.extend(tab.format(&StyleEdit::Edges(edges)));
    };
    let on = Some(line);
    let top = Edges {
        top: on,
        ..Edges::default()
    };
    let bottom = Edges {
        bottom: on,
        ..Edges::default()
    };
    let left = Edges {
        left: on,
        ..Edges::default()
    };
    let right = Edges {
        right: on,
        ..Edges::default()
    };
    match which {
        Border::None => apply(
            tab,
            range,
            Edges {
                left: Some(None),
                right: Some(None),
                top: Some(None),
                bottom: Some(None),
            },
        ),
        Border::All => apply(
            tab,
            range,
            Edges {
                left: on,
                right: on,
                top: on,
                bottom: on,
            },
        ),
        Border::Top => apply(tab, part(r0, r0, c0, c1), top),
        Border::Bottom => apply(tab, part(r1, r1, c0, c1), bottom),
        Border::Left => apply(tab, part(r0, r1, c0, c0), left),
        Border::Right => apply(tab, part(r0, r1, c1, c1), right),
        Border::Outline => {
            apply(tab, part(r0, r0, c0, c1), top);
            apply(tab, part(r1, r1, c0, c1), bottom);
            apply(tab, part(r0, r1, c0, c0), left);
            apply(tab, part(r0, r1, c1, c1), right);
        }
        Border::Inside => {
            if c1 > c0 {
                apply(tab, part(r0, r1, c0, c1 - 1), right);
                apply(tab, part(r0, r1, c0 + 1, c1), left);
            }
            if r1 > r0 {
                apply(tab, part(r0, r1 - 1, c0, c1), bottom);
                apply(tab, part(r0 + 1, r1, c0, c1), top);
            }
        }
    }
}
