//! Writing the tracked changes of tables back: `w:cellIns`, `w:cellDel`,
//! `w:cellMerge`, `w:tcPrChange`, `w:trPrChange`, `w:tblPrExChange`,
//! `w:tblPrChange` and `w:tblGridChange`.
//!
//! A record that is as it was read keeps its bytes. One that was accepted is
//! taken out. One that was rejected is taken out too, and what the model
//! does not hold of the old properties (the children of the old `tcPr`,
//! `trPr`, `tblPr`, `tblPrEx` the model has no field for) is taken from the
//! old element the original bytes have: the modeled values are the model's,
//! written by the ordinary code. A record made here is written from the
//! model's old values.

use aster_writer::{Align, CellValues, Change, Row, Table, TableProps, VMerge};

use super::table::{TCPR_ORDER, put_tc};
use super::*;
use crate::xml_edit::edit_children;

/// The children of a `tcPr` the model has no field for.
const TCPR_UNMODELED: [&str; 6] = [
    "cnfStyle",
    "noWrap",
    "textDirection",
    "tcFitText",
    "hideMark",
    "headers",
];

/// The children of a `trPr` the model has no field for.
const TRPR_UNMODELED: [&str; 5] = ["cnfStyle", "divId", "tblCellSpacing", "jc", "hidden"];

/// The children of a `tblPr` the model has no field for.
const TBLPR_UNMODELED: [&str; 8] = [
    "tblStyleRowBandSize",
    "tblStyleColBandSize",
    "tblpPr",
    "tblOverlap",
    "bidiVisual",
    "tblCellSpacing",
    "tblCaption",
    "tblDescription",
];

/// The element `name` among the children of `xml`.
fn child_of<'x>(xml: &'x str, name: &str) -> Option<&'x str> {
    children(xml)
        .into_iter()
        .find(|c| c.name == name)
        .map(|c| &xml[c.start..c.end])
}

/// The old properties element inside the `…PrChange` record of a
/// properties element: `<w:tcPr>` inside `<w:tcPrChange>` of `pr`.
fn old_properties<'x>(pr: &'x str, change: &str, inner_name: &str) -> Option<&'x str> {
    child_of(child_of(pr, change)?, inner_name)
}

impl<'a> Saver<'a> {
    /// ` w:id=".." w:author=".." w:date=".."` of a change.
    pub(super) fn change_attrs(&self, change: &Change) -> String {
        let w = &self.w;
        let mut out = format!(
            " {w}id=\"{}\" {w}author=\"{}\"",
            change.id,
            escape_attribute(&change.author)
        );
        if let Some(date) = &change.date {
            out.push_str(&format!(" {w}date=\"{}\"", escape_attribute(date)));
        }
        out
    }

    /// The old properties of a cell as the content of a `tcPr`.
    fn cell_values_pr(&self, v: &CellValues) -> String {
        let w = &self.w;
        let mut out = String::new();
        if let Some(width) = v.width {
            out.push_str(&format!("<{w}tcW {w}w=\"{width}\" {w}type=\"dxa\"/>"));
        }
        if v.span > 1 {
            out.push_str(&format!("<{w}gridSpan {w}val=\"{}\"/>", v.span));
        }
        match v.merge {
            VMerge::None => {}
            VMerge::Start => out.push_str(&format!("<{w}vMerge {w}val=\"restart\"/>")),
            VMerge::Continue => out.push_str(&format!("<{w}vMerge/>")),
        }
        if v.borders.iter().any(Option::is_some) {
            out.push_str(&borders_element(
                w,
                "tcBorders",
                &v.borders,
                None,
                ["left", "top", "right", "bottom"],
            ));
        }
        if let Some(fill) = v.shading {
            out.push_str(&format!(
                "<{w}shd {w}val=\"clear\" {w}color=\"auto\" {w}fill=\"{}\"/>",
                hex(fill)
            ));
        }
        let [l, t, r, b] = v.margins;
        out.push_str(&format!(
            "<{w}tcMar><{w}top {w}w=\"{t}\" {w}type=\"dxa\"/><{w}left {w}w=\"{l}\" {w}type=\"dxa\"/><{w}bottom {w}w=\"{b}\" {w}type=\"dxa\"/><{w}right {w}w=\"{r}\" {w}type=\"dxa\"/></{w}tcMar>"
        ));
        match v.align {
            CellAlign::Top => {}
            CellAlign::Center => out.push_str(&format!("<{w}vAlign {w}val=\"center\"/>")),
            CellAlign::Bottom => out.push_str(&format!("<{w}vAlign {w}val=\"bottom\"/>")),
        }
        out
    }

    /// The record elements a cell's `tcPr` ends with, from the model, each
    /// one only where `wanted` says so.
    fn cell_record(&self, cell: &aster_writer::Cell, name: &str) -> String {
        let w = &self.w;
        let t = &cell.track;
        match name {
            "cellIns" => t.inserted.as_ref().map_or(String::new(), |c| {
                format!("<{w}cellIns{}/>", self.change_attrs(c))
            }),
            "cellDel" => t.deleted.as_ref().map_or(String::new(), |c| {
                format!("<{w}cellDel{}/>", self.change_attrs(c))
            }),
            "cellMerge" => match t.merged.as_ref().filter(|m| !m.rejected) {
                Some(m) => {
                    let value = |v: VMerge| match v {
                        VMerge::None => None,
                        VMerge::Start => Some("rest"),
                        VMerge::Continue => Some("cont"),
                    };
                    let mut out = format!("<{w}cellMerge{}", self.change_attrs(&m.change));
                    if let Some(v) = value(m.now) {
                        out.push_str(&format!(" {w}vMerge=\"{v}\""));
                    }
                    if let Some(v) = value(m.original) {
                        out.push_str(&format!(" {w}vMergeOrig=\"{v}\""));
                    }
                    out.push_str("/>");
                    out
                }
                None => String::new(),
            },
            _ => match t.was.as_ref().filter(|was| !was.rejected) {
                Some(was) => format!(
                    "<{w}tcPrChange{}><{w}tcPr>{}</{w}tcPr></{w}tcPrChange>",
                    self.change_attrs(&was.change),
                    self.cell_values_pr(&was.values)
                ),
                None => String::new(),
            },
        }
    }

    /// The records of a cell written for a `tcPr` made here, to follow
    /// `vAlign`.
    pub(super) fn cell_records(&self, cell: &aster_writer::Cell) -> String {
        ["cellIns", "cellDel", "cellMerge", "tcPrChange"]
            .iter()
            .map(|name| self.cell_record(cell, name))
            .collect()
    }

    /// `pr`, the `tcPr` of a cell as read with the model's changes patched
    /// in, with the cell's records as the model has them; `old` is the cell's
    /// `tcPr` as it was in the file.
    pub(super) fn patch_cell_records(
        &self,
        mut pr: String,
        cell: &aster_writer::Cell,
        ocell: &aster_writer::Cell,
        old: Option<&str>,
    ) -> String {
        let (t, o) = (&cell.track, &ocell.track);
        if t == o {
            return pr;
        }
        // A rejected change gives back the old properties the model does not
        // hold.
        if t.was.as_ref().is_some_and(|w| w.rejected)
            && o.was.as_ref().is_some_and(|w| !w.rejected)
            && let Some(old_pr) = old.and_then(|o| old_properties(o, "tcPrChange", "tcPr"))
        {
            for name in TCPR_UNMODELED {
                let element = child_of(old_pr, name).unwrap_or("");
                pr = put_tc(&pr, name, element);
            }
        }
        if t.inserted != o.inserted {
            pr = put_tc(&pr, "cellIns", &self.cell_record(cell, "cellIns"));
        }
        if t.deleted != o.deleted {
            pr = put_tc(&pr, "cellDel", &self.cell_record(cell, "cellDel"));
        }
        if t.merged != o.merged {
            pr = put_tc(&pr, "cellMerge", &self.cell_record(cell, "cellMerge"));
        }
        if t.was != o.was {
            pr = edit_children(
                &pr,
                &["tcPrChange"],
                &self.cell_record(cell, "tcPrChange"),
                &[],
            );
        }
        debug_assert!(TCPR_ORDER.contains(&"cellIns"));
        pr
    }

    // -- rows ------------------------------------------------------------

    /// `<w:trPrChange>` for a row made here.
    pub(super) fn row_record(&self, row: &Row, columns: &[i32]) -> String {
        let w = &self.w;
        let Some(was) = row.track.was.as_ref().filter(|was| !was.rejected) else {
            return String::new();
        };
        let old = Row {
            height: was.height,
            header: was.header,
            cant_split: was.cant_split,
            grid_before: was.grid_before,
            grid_after: was.grid_after,
            ..Row::default()
        };
        format!(
            "<{w}trPrChange{}><{w}trPr>{}</{w}trPr></{w}trPrChange>",
            self.change_attrs(&was.change),
            self.row_pr_items(&old, columns)
        )
    }

    /// The `trPrChange` element a rewritten row's `trPr` ends with: as it
    /// was where the record is, from the model where it is new, none where it
    /// is gone. `old` is the `trPr` as it was.
    pub(super) fn row_record_kept(
        &self,
        row: &Row,
        orow: &Row,
        old: Option<&str>,
        columns: &[i32],
    ) -> String {
        if row.track.was == orow.track.was {
            return old
                .and_then(|o| child_of(o, "trPrChange"))
                .map_or_else(|| self.row_record(row, columns), str::to_owned);
        }
        self.row_record(row, columns)
    }

    /// The children of the old `trPr` that a rejected change gives back and
    /// the model has no field for, as the element's children that replace
    /// the current ones of the same names. `None` when no change was
    /// rejected.
    pub(super) fn row_pr_restored(&self, row: &Row, orow: &Row, old: &str) -> Option<String> {
        if row.track.was.as_ref().is_some_and(|w| w.rejected)
            && orow.track.was.as_ref().is_some_and(|w| !w.rejected)
        {
            let old_pr = old_properties(old, "trPrChange", "trPr")?;
            let mut pr = old.to_owned();
            for name in TRPR_UNMODELED {
                let element = child_of(old_pr, name).unwrap_or("");
                pr = edit_children(&pr, &[name], element, &["ins", "del", "trPrChange"]);
            }
            return Some(pr);
        }
        None
    }

    /// The start of a row (what comes before its cells: its start tag,
    /// `tblPrEx`, `trPr`), with the record of `tblPrEx` as the model has it.
    /// `end` is the row's end tag.
    pub(super) fn patch_row_ex(&self, start: String, end: &str, row: &Row, orow: &Row) -> String {
        if row.track.ex_was == orow.track.ex_was {
            return start;
        }
        let whole = format!("{start}{end}");
        let Some(ex) = children(&whole).into_iter().find(|c| c.name == "tblPrEx") else {
            return start;
        };
        let element = &whole[ex.start..ex.end];
        let rejected = row.track.ex_was.as_ref().is_some_and(|w| w.rejected);
        let old_inner = child_of(element, "tblPrExChange").and_then(|c| child_of(c, "tblPrEx"));
        let (open, close) = inner(element);
        let new = if element[..open].ends_with("/>") {
            element.to_owned()
        } else if rejected && let Some(old_inner) = old_inner {
            let (oo, oc) = inner(old_inner);
            let body = if old_inner[..oo].ends_with("/>") {
                ""
            } else {
                &old_inner[oo..oc]
            };
            format!("{}{body}{}", &element[..open], &element[close..])
        } else {
            edit_children(element, &["tblPrExChange"], "", &[])
        };
        format!(
            "{}{new}{}",
            &whole[..ex.start],
            &whole[ex.end..whole.len() - end.len()]
        )
    }

    // -- tables ----------------------------------------------------------

    /// `pr`, a table's `tblPr` with what the model changed patched in, with
    /// the record of its properties as the model has it. `old` is the `tblPr`
    /// as it was.
    pub(super) fn patch_table_records(&self, mut pr: String, model: &Table, ot: &Table) -> String {
        if model.track.was == ot.track.was {
            return pr;
        }
        let w = &self.w;
        let rejected = model.track.was.as_ref().is_some_and(|w| w.rejected);
        if rejected
            && ot.track.was.as_ref().is_some_and(|w| !w.rejected)
            && let Some(old_pr) = old_properties(&pr, "tblPrChange", "tblPr").map(str::to_owned)
        {
            for name in TBLPR_UNMODELED {
                let element = child_of(&old_pr, name).unwrap_or("");
                pr = edit_children(&pr, &[name], element, &["tblPrChange"]);
            }
        }
        let element = match model.track.was.as_ref().filter(|was| !was.rejected) {
            Some(was) => format!(
                "<{w}tblPrChange{}>{}</{w}tblPrChange>",
                self.change_attrs(&was.change),
                self.old_tbl_pr(&was.props, &pr)
            ),
            None => String::new(),
        };
        edit_children(&pr, &["tblPrChange"], &element, &[])
    }

    /// The old `tblPr` of a record: the properties the model holds as they
    /// were, and what an edit does not touch (the width, the borders, the
    /// shading and what the model has no field for) as the current `tblPr`
    /// `now` has it.
    fn old_tbl_pr(&self, props: &TableProps, now: &str) -> String {
        const ORDER: [&str; 17] = [
            "tblStyle",
            "tblpPr",
            "tblOverlap",
            "bidiVisual",
            "tblStyleRowBandSize",
            "tblStyleColBandSize",
            "tblW",
            "jc",
            "tblCellSpacing",
            "tblInd",
            "tblBorders",
            "shd",
            "tblLayout",
            "tblCellMar",
            "tblLook",
            "tblCaption",
            "tblDescription",
        ];
        let w = &self.w;
        let mut old = format!("<{w}tblPr>{}</{w}tblPr>", self.table_props_pr(props));
        for (i, name) in ORDER.iter().enumerate() {
            let carried = *name == "tblW"
                || *name == "tblBorders"
                || *name == "shd"
                || TBLPR_UNMODELED.contains(name);
            if carried
                && child_of(&old, name).is_none()
                && let Some(element) = child_of(now, name)
            {
                old = edit_children(&old, &[], element, &ORDER[i + 1..]);
            }
        }
        old
    }

    /// The children of a `tblPr` for the properties the model holds.
    fn table_props_pr(&self, props: &TableProps) -> String {
        let w = &self.w;
        let mut out = String::new();
        if let Some(style) = &props.style {
            out.push_str(&format!(
                "<{w}tblStyle {w}val=\"{}\"/>",
                escape_attribute(style)
            ));
        }
        match props.align {
            Align::Center => out.push_str(&format!("<{w}jc {w}val=\"center\"/>")),
            Align::Right => out.push_str(&format!("<{w}jc {w}val=\"right\"/>")),
            _ => {}
        }
        out.push_str(&format!(
            "<{w}tblInd {w}w=\"{}\" {w}type=\"dxa\"/>",
            props.indent
        ));
        if props.fixed_layout {
            out.push_str(&format!("<{w}tblLayout {w}type=\"fixed\"/>"));
        }
        let [left, top, right, bottom] = props.cell_margins;
        out.push_str(&format!(
            "<{w}tblCellMar><{w}top {w}w=\"{top}\" {w}type=\"dxa\"/><{w}left {w}w=\"{left}\" {w}type=\"dxa\"/><{w}bottom {w}w=\"{bottom}\" {w}type=\"dxa\"/><{w}right {w}w=\"{right}\" {w}type=\"dxa\"/></{w}tblCellMar>"
        ));
        out.push_str(&super::table::look_element(w, props.look));
        out
    }

    /// The `tblPrChange` of a table made here, for the end of its `tblPr`.
    pub(super) fn table_record(&self, table: &Table) -> String {
        let w = &self.w;
        match table.track.was.as_ref().filter(|was| !was.rejected) {
            Some(was) => format!(
                "<{w}tblPrChange{}><{w}tblPr>{}</{w}tblPr></{w}tblPrChange>",
                self.change_attrs(&was.change),
                self.table_props_pr(&was.props)
            ),
            None => String::new(),
        }
    }

    /// `<w:tblGridChange>` of a table made here.
    pub(super) fn grid_record(&self, table: &Table) -> String {
        let w = &self.w;
        match table.track.grid_was.as_ref().filter(|was| !was.rejected) {
            Some(was) => {
                let cols: String = was
                    .columns
                    .iter()
                    .map(|c| format!("<{w}gridCol {w}w=\"{c}\"/>"))
                    .collect();
                format!(
                    "<{w}tblGridChange{}><{w}tblGrid>{cols}</{w}tblGrid></{w}tblGridChange>",
                    self.change_attrs(&was.change)
                )
            }
            None => String::new(),
        }
    }

    /// The grid element `grid` (as the code wrote it) with the record of the
    /// grid as the model has it; `old` is the grid element as it was.
    pub(super) fn patch_grid_records(
        &self,
        grid: String,
        old: &str,
        model: &Table,
        ot: &Table,
    ) -> String {
        let element = if model.track.grid_was == ot.track.grid_was {
            // Unchanged: the record as it was.
            child_of(old, "tblGridChange").map_or_else(|| self.grid_record(model), str::to_owned)
        } else {
            self.grid_record(model)
        };
        edit_children(&grid, &["tblGridChange"], &element, &[])
    }
}
