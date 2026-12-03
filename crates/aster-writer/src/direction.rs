//! The direction text runs in: in a table cell (`w:tcPr/w:textDirection`),
//! in a text box (`wps:bodyPr/@vert`, or `layout-flow` in VML) and in a
//! section (`w:sectPr/w:textDirection`).
//!
//! Only the reader sets it; no command changes it. The saver keeps the
//! element or attribute it read as it was.

/// Which way the lines of a block of text run, and how the characters of
/// East Asian text stand in them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TextDir {
    /// Lines run left to right and stack downwards.
    #[default]
    Horizontal,
    /// Lines run from the top down and stack from the right to the left; the
    /// whole block is turned a quarter turn clockwise, East Asian characters
    /// too (`vert`, `tbRlV`).
    Down,
    /// Like [`TextDir::Down`], but East Asian characters stand upright in the
    /// line while Latin letters lie on their side (`eaVert`, `tbRl`).
    DownUpright,
    /// Lines run from the bottom up and stack from the left to the right: a
    /// quarter turn counter-clockwise (`vert270`, `btLr`).
    Up,
}

impl TextDir {
    /// The lines run down or up the page.
    pub fn is_vertical(self) -> bool {
        self != TextDir::Horizontal
    }

    /// The direction of a cell's `w:textDirection` value. `lrTbV` is read as
    /// horizontal and `tbLrV` as [`TextDir::Up`] (the nearest ones the
    /// layout has); an unknown value is horizontal.
    pub fn from_cell(value: &str) -> Self {
        match value {
            "tbRl" => TextDir::DownUpright,
            "tbRlV" => TextDir::Down,
            "btLr" | "tbLrV" => TextDir::Up,
            _ => TextDir::Horizontal,
        }
    }

    /// The direction of `wps:bodyPr`'s `vert`; `wordArtVert`, `wordArtVertRtl`
    /// and `mongolianVert` are read as `eaVert`.
    pub fn from_body(value: &str) -> Self {
        match value {
            "vert" => TextDir::Down,
            "vert270" => TextDir::Up,
            "eaVert" | "mongolianVert" | "wordArtVert" | "wordArtVertRtl" => TextDir::DownUpright,
            _ => TextDir::Horizontal,
        }
    }

    /// The direction a VML text box's `style` asks for: `layout-flow:vertical`
    /// turns the text clockwise, with `mso-layout-flow-alt:bottom-to-top`
    /// counter-clockwise.
    pub fn from_style(style: &str) -> Self {
        let find = |key: &str| {
            style.split(';').find_map(|part| {
                let (k, v) = part.split_once(':')?;
                k.trim()
                    .eq_ignore_ascii_case(key)
                    .then(|| v.trim().to_ascii_lowercase())
            })
        };
        let flow = find("layout-flow");
        let alt = find("mso-layout-flow-alt");
        match (flow.as_deref(), alt.as_deref()) {
            (_, Some("bottom-to-top")) => TextDir::Up,
            (Some("vertical"), _) => TextDir::Down,
            (Some("vertical-ideographic"), _) => TextDir::DownUpright,
            _ => TextDir::Horizontal,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::TextDir;

    #[test]
    fn values_of_the_file_map_to_the_nearest_direction() {
        assert_eq!(TextDir::from_cell("tbRl"), TextDir::DownUpright);
        assert_eq!(TextDir::from_cell("tbRlV"), TextDir::Down);
        assert_eq!(TextDir::from_cell("btLr"), TextDir::Up);
        assert_eq!(TextDir::from_cell("lrTb"), TextDir::Horizontal);
        assert_eq!(TextDir::from_body("vert270"), TextDir::Up);
        assert_eq!(TextDir::from_body("wordArtVert"), TextDir::DownUpright);
        assert_eq!(TextDir::from_body("horz"), TextDir::Horizontal);
        assert_eq!(
            TextDir::from_style("width:10pt;layout-flow:vertical"),
            TextDir::Down
        );
        assert_eq!(
            TextDir::from_style("layout-flow:vertical;mso-layout-flow-alt:bottom-to-top"),
            TextDir::Up
        );
        assert_eq!(TextDir::from_style("width:10pt"), TextDir::Horizontal);
    }
}
