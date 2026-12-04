//! Table options: the style flags (header row, banded rows ...), the table
//! style, cell margins and the direction of a cell's text.
//!
//! The flags are the attributes of `a:tblPr`; the look they give comes from
//! the table style by position (see [`crate::table`]), so switching one
//! restyles the cells and nothing else changes in the model. The style a
//! table can be given are those the file's `tableStyles.xml` lists
//! ([`Table::styles`]); built-in styles the file does not carry are not
//! offered (the reader only knows PowerPoint's default one).

use std::sync::Arc;

use crate::{Anchor, CellRange, Rgba, Table, TableStyle, TextBody};

/// One of the six switches of a table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableOption {
    HeaderRow,
    TotalRow,
    BandedRows,
    FirstColumn,
    LastColumn,
    BandedColumns,
}

impl TableOption {
    pub const ALL: [TableOption; 6] = [
        TableOption::HeaderRow,
        TableOption::TotalRow,
        TableOption::BandedRows,
        TableOption::FirstColumn,
        TableOption::LastColumn,
        TableOption::BandedColumns,
    ];
}

/// Which way the text of a cell runs (`vert` of `a:tcPr`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CellDirection {
    /// `horz`, and what the file says nothing about.
    #[default]
    Horizontal,
    /// `vert`: turned 90 degrees clockwise.
    Rotate90,
    /// `vert270`: turned 270 degrees.
    Rotate270,
    /// `wordArtVert`: upright letters one below the other.
    Stacked,
    /// `eaVert`: East Asian vertical text, characters of that script upright.
    EastAsian,
    /// `mongolianVert`: lines run down, stacked from the left to the right.
    Mongolian,
    /// `wordArtVertRtl`: upright letters one below the other, lines stacked
    /// from the right to the left.
    StackedRtl,
    /// Another value of the file: kept as read, not offered, drawn
    /// horizontally.
    Other,
}

impl CellDirection {
    /// The value of the `vert` attribute; `None` for `Other`, whose value
    /// the model does not keep (the attribute is left alone).
    pub fn attribute(self) -> Option<&'static str> {
        match self {
            CellDirection::Horizontal => Some("horz"),
            CellDirection::Rotate90 => Some("vert"),
            CellDirection::Rotate270 => Some("vert270"),
            CellDirection::Stacked => Some("wordArtVert"),
            CellDirection::EastAsian => Some("eaVert"),
            CellDirection::Mongolian => Some("mongolianVert"),
            CellDirection::StackedRtl => Some("wordArtVertRtl"),
            CellDirection::Other => None,
        }
    }

    pub fn from_attribute(value: &str) -> Self {
        match value {
            "horz" => CellDirection::Horizontal,
            "vert" => CellDirection::Rotate90,
            "vert270" => CellDirection::Rotate270,
            "wordArtVert" => CellDirection::Stacked,
            "eaVert" => CellDirection::EastAsian,
            "mongolianVert" => CellDirection::Mongolian,
            "wordArtVertRtl" => CellDirection::StackedRtl,
            _ => CellDirection::Other,
        }
    }

    /// The direction of the lines the view lays the cell's text out in.
    pub fn text_direction(self) -> crate::TextDirection {
        use crate::TextDirection;
        match self {
            CellDirection::Horizontal | CellDirection::Other => TextDirection::Horizontal,
            CellDirection::Rotate90 => TextDirection::Down,
            CellDirection::Rotate270 => TextDirection::Up,
            CellDirection::Stacked => TextDirection::Stacked,
            CellDirection::EastAsian => TextDirection::EastAsian,
            CellDirection::Mongolian => TextDirection::Mongolian,
            CellDirection::StackedRtl => TextDirection::StackedRtl,
        }
    }
}

/// A table style a table can be given, for a menu.
#[derive(Clone, Debug, PartialEq)]
pub struct TableStyleChoice {
    /// `a:tableStyleId`.
    pub id: String,
    /// `styleName`; the id when the file gives none.
    pub name: String,
    pub style: Arc<TableStyle>,
}

/// A few colours that show what a style looks like.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct StyleSwatch {
    /// The first row's fill.
    pub header: Option<Rgba>,
    /// The fill of the first band of rows.
    pub band: Option<Rgba>,
    /// The fill of the whole table (the second band).
    pub body: Option<Rgba>,
    /// The colour of the lines between cells.
    pub line: Option<Rgba>,
}

impl TableStyle {
    /// The colours a menu shows for this style.
    pub fn swatch(&self) -> StyleSwatch {
        use crate::StylePart::*;
        let fill = |part| {
            self.parts
                .iter()
                .find(|(p, _)| *p == part)
                .and_then(|(_, look)| look.fill.clone().flatten())
                .and_then(|fill| fill.main_color())
        };
        let line = self
            .parts
            .iter()
            .find(|(p, _)| *p == Whole)
            .and_then(|(_, look)| look.borders.iter().flatten().flatten().next())
            .map(|outline| outline.color);
        StyleSwatch {
            header: fill(FirstRow),
            band: fill(Band1H),
            body: fill(Whole),
            line,
        }
    }
}

impl TableStyleChoice {
    pub fn swatch(&self) -> StyleSwatch {
        self.style.swatch()
    }
}

impl Table {
    /// Whether an option is on.
    pub fn option(&self, option: TableOption) -> bool {
        let flags = &self.flags;
        match option {
            TableOption::HeaderRow => flags.first_row,
            TableOption::TotalRow => flags.last_row,
            TableOption::BandedRows => flags.band_row,
            TableOption::FirstColumn => flags.first_col,
            TableOption::LastColumn => flags.last_col,
            TableOption::BandedColumns => flags.band_col,
        }
    }

    /// Switch an option; the cells take the look of their place again.
    /// False when it was as asked.
    pub fn set_option(&mut self, option: TableOption, on: bool) -> bool {
        if self.option(option) == on {
            return false;
        }
        let flags = &mut self.flags;
        match option {
            TableOption::HeaderRow => flags.first_row = on,
            TableOption::TotalRow => flags.last_row = on,
            TableOption::BandedRows => flags.band_row = on,
            TableOption::FirstColumn => flags.first_col = on,
            TableOption::LastColumn => flags.last_col = on,
            TableOption::BandedColumns => flags.band_col = on,
        }
        self.restyle();
        true
    }

    /// The styles the table can be given: those its file lists, in name
    /// order. Empty when the file has no style but the table's own.
    pub fn style_choices(&self) -> &[TableStyleChoice] {
        &self.styles
    }

    /// Give the table the style `id` from [`Table::style_choices`]. False
    /// when the table has it already or the file has no such style.
    pub fn set_style(&mut self, id: &str) -> bool {
        if self.style_id.as_deref() == Some(id) {
            return false;
        }
        let Some(choice) = self.styles.iter().find(|choice| choice.id == id) else {
            return false;
        };
        self.style = Some(choice.style.clone());
        self.style_id = Some(choice.id.clone());
        self.restyle();
        true
    }

    /// Set the margins of the cells of `range` (merged cells covered are
    /// included): left, top, right, bottom in EMU, `None` leaves a side as
    /// it is. False when nothing changed.
    pub fn set_margins(&mut self, range: CellRange, margins: [Option<i64>; 4]) -> bool {
        let base = self.base_levels.clone();
        let mut changed = false;
        for (r, c) in self.origins_in(range) {
            let Some(cell) = self.cell_mut((r, c)) else {
                continue;
            };
            let body = cell.text.get_or_insert_with(|| TextBody {
                levels: base.clone(),
                ..TextBody::default()
            });
            for (side, margin) in margins.iter().enumerate() {
                if let Some(margin) = margin {
                    let margin = (*margin).clamp(0, MAX_MARGIN);
                    if body.insets[side] != margin {
                        body.insets[side] = margin;
                        changed = true;
                    }
                }
            }
        }
        changed
    }

    /// Set the direction of the text of the cells of `range`.
    pub fn set_direction(&mut self, range: CellRange, direction: CellDirection) -> bool {
        let mut changed = false;
        for (r, c) in self.origins_in(range) {
            if let Some(cell) = self.cell_mut((r, c))
                && cell.direction != direction
            {
                cell.direction = direction;
                changed = true;
            }
        }
        changed
    }

    /// The cells of `range` that show something, row by row.
    pub fn origins_in(&self, range: CellRange) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        for r in range.first.0..=range.last.0 {
            for c in range.first.1..=range.last.1 {
                if self.cell((r, c)).is_some_and(|cell| !cell.merged) {
                    out.push((r, c));
                }
            }
        }
        out
    }

    /// The margins (left, top, right, bottom) the cells of `range` share:
    /// `None` for a side where they differ.
    pub fn margins_of(&self, range: CellRange) -> [Option<i64>; 4] {
        let defaults = TextBody::default().insets;
        let mut out: [Option<Option<i64>>; 4] = [None; 4];
        for at in self.origins_in(range) {
            let insets = self
                .cell(at)
                .and_then(|cell| cell.text.as_ref())
                .map_or(defaults, |body| body.insets);
            for side in 0..4 {
                out[side] = match out[side] {
                    None => Some(Some(insets[side])),
                    Some(Some(value)) if value == insets[side] => Some(Some(value)),
                    _ => Some(None),
                };
            }
        }
        out.map(|side| side.flatten())
    }

    /// The direction the cells of `range` share; `None` where they differ.
    pub fn direction_of(&self, range: CellRange) -> Option<CellDirection> {
        let mut found: Option<CellDirection> = None;
        for at in self.origins_in(range) {
            let direction = self.cell(at)?.direction;
            match found {
                None => found = Some(direction),
                Some(d) if d == direction => {}
                _ => return None,
            }
        }
        found
    }

    /// The vertical anchor the cells of `range` share.
    pub fn anchor_of(&self, range: CellRange) -> Option<Anchor> {
        let mut found: Option<Anchor> = None;
        for at in self.origins_in(range) {
            let anchor = self
                .cell(at)
                .and_then(|cell| cell.text.as_ref())
                .map_or(Anchor::Top, |body| body.anchor);
            match found {
                None => found = Some(anchor),
                Some(a) if a == anchor => {}
                _ => return None,
            }
        }
        found
    }
}

/// The largest margin: 2 inches, more than any table cell has use for.
pub const MAX_MARGIN: i64 = 1_828_800;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Fill, SlideLook};

    fn table() -> Table {
        let style =
            TableStyle::medium_style_2([0x44, 0x72, 0xC4, 0xff], [0xff; 4], [0, 0, 0, 0xff]);
        Table::new_table(4, 3, (3_000_000, 1_600_000), style, &SlideLook::default()).unwrap()
    }

    #[test]
    fn switching_the_header_row_restyles_the_cells() {
        let mut t = table();
        let accent = Some(Fill::Solid([0x44, 0x72, 0xC4, 0xff]));
        assert!(t.option(TableOption::HeaderRow));
        assert_eq!(t.cell((0, 0)).unwrap().fill, accent);
        assert!(t.set_option(TableOption::HeaderRow, false));
        assert_ne!(t.cell((0, 0)).unwrap().fill, accent);
        // The text of the old header is no longer bold.
        let looks = t.cell((0, 0)).unwrap().text.as_ref().unwrap().level_looks();
        assert!(!looks[0].bold);
        assert!(!t.set_option(TableOption::HeaderRow, false));
        assert!(t.set_option(TableOption::HeaderRow, true));
        assert_eq!(t.cell((0, 0)).unwrap().fill, accent);
        let looks = t.cell((0, 0)).unwrap().text.as_ref().unwrap().level_looks();
        assert!(looks[0].bold);
    }

    #[test]
    fn banding_columns_and_the_total_row_show_in_the_fills() {
        let mut t = table();
        let before: Vec<_> = (0..3)
            .map(|c| t.cell((2, c)).unwrap().fill.clone())
            .collect();
        assert!(t.set_option(TableOption::BandedColumns, true));
        let after: Vec<_> = (0..3)
            .map(|c| t.cell((2, c)).unwrap().fill.clone())
            .collect();
        assert_ne!(before, after);
        assert!(t.set_option(TableOption::TotalRow, true));
        assert_eq!(
            t.cell((3, 1)).unwrap().fill,
            Some(Fill::Solid([0x44, 0x72, 0xC4, 0xff]))
        );
        assert!(t.set_option(TableOption::FirstColumn, true));
        assert!(t.set_option(TableOption::LastColumn, true));
        assert!(TableOption::ALL.iter().filter(|o| t.option(**o)).count() == 6);
    }

    #[test]
    fn a_style_from_the_file_replaces_the_look() {
        let mut t = table();
        let other = TableStyle {
            parts: vec![(
                crate::StylePart::Whole,
                crate::PartLook {
                    fill: Some(Some(Fill::Solid([9, 9, 9, 0xff]))),
                    ..Default::default()
                },
            )],
        };
        t.styles = Arc::new(vec![TableStyleChoice {
            id: "{X}".into(),
            name: "Other".into(),
            style: Arc::new(other),
        }]);
        assert!(!t.set_style("{nothing}"));
        assert!(t.set_style("{X}"));
        assert_eq!(t.style_id.as_deref(), Some("{X}"));
        assert_eq!(
            t.cell((2, 1)).unwrap().fill,
            Some(Fill::Solid([9, 9, 9, 0xff]))
        );
        assert!(!t.set_style("{X}"));
        let swatch = t.style_choices()[0].swatch();
        assert_eq!(swatch.body, Some([9, 9, 9, 0xff]));
        assert_eq!(swatch.header, None);
    }

    #[test]
    fn margins_and_direction_are_set_on_the_range_and_read_back() {
        let mut t = table();
        let range = CellRange::new((1, 0), (2, 1));
        assert_eq!(
            t.margins_of(range),
            [Some(91_440), Some(45_720), Some(91_440), Some(45_720)]
        );
        assert!(t.set_margins(range, [Some(200_000), None, None, Some(10)]));
        assert_eq!(
            t.margins_of(range),
            [Some(200_000), Some(45_720), Some(91_440), Some(10)]
        );
        assert!(!t.set_margins(range, [Some(200_000), None, None, None]));
        // One cell outside the range differs.
        let wide = CellRange::new((0, 0), (2, 1));
        assert_eq!(t.margins_of(wide)[0], None);
        assert!(t.set_margins(range, [Some(-5), None, Some(i64::MAX), None]));
        assert_eq!(t.margins_of(range)[0], Some(0));
        assert_eq!(t.margins_of(range)[2], Some(MAX_MARGIN));
        assert_eq!(t.direction_of(range), Some(CellDirection::Horizontal));
        assert!(t.set_direction(range, CellDirection::Rotate270));
        assert_eq!(t.direction_of(range), Some(CellDirection::Rotate270));
        assert_eq!(t.direction_of(wide), None);
        assert!(!t.set_direction(range, CellDirection::Rotate270));
        assert_eq!(
            CellDirection::from_attribute("vert270"),
            CellDirection::Rotate270
        );
        assert_eq!(
            CellDirection::from_attribute("eaVert"),
            CellDirection::EastAsian
        );
        assert_eq!(CellDirection::from_attribute("tbRlV"), CellDirection::Other);
        assert_eq!(CellDirection::Other.attribute(), None);
        for direction in [
            CellDirection::Horizontal,
            CellDirection::Rotate90,
            CellDirection::Rotate270,
            CellDirection::Stacked,
            CellDirection::EastAsian,
            CellDirection::Mongolian,
            CellDirection::StackedRtl,
        ] {
            let name = direction.attribute().unwrap();
            assert_eq!(CellDirection::from_attribute(name), direction);
            assert_eq!(
                direction.text_direction(),
                crate::TextDirection::from_name(name)
            );
        }
    }
}
