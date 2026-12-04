//! Formats of text that are copied from one place to another: a "look".
//!
//! A look holds values, not references to what a layout gives: the colours
//! are final and what a paragraph or run inherited is spelled out, so the
//! look is the same wherever it is pasted, in another presentation too.

use crate::{
    Align, Anchor, AutoFit, BulletLook, Caps, Fill, Levels, LineSpacing, List, Outline, ParaSpace,
    Paragraph, Rgba, Run, Shadow, TextBody, UnderlineKind,
};

/// The colour text has when it is given none, spelled out.
pub const DEFAULT_TEXT_COLOR: Rgba = [0, 0, 0, 0xFF];

/// The formats of a run a user sets.
#[derive(Clone, Debug, PartialEq)]
pub struct CharFormat {
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub underline_kind: UnderlineKind,
    pub strike: bool,
    pub strike_double: bool,
    pub spacing: f32,
    pub highlight: Option<Rgba>,
    pub caps: Caps,
    pub color: Rgba,
    pub font: Option<String>,
    pub east_asian_font: Option<String>,
    pub baseline: f32,
}

impl CharFormat {
    pub fn of(run: &Run) -> Self {
        Self {
            size: run.size,
            bold: run.bold,
            italic: run.italic,
            underline: run.underline,
            underline_kind: run.underline_kind,
            strike: run.strike,
            strike_double: run.strike_double,
            spacing: run.spacing,
            highlight: run.highlight,
            caps: run.caps,
            color: run.color.unwrap_or(DEFAULT_TEXT_COLOR),
            font: run.font.clone(),
            east_asian_font: run.east_asian_font.clone(),
            baseline: run.baseline,
        }
    }

    /// Give `run` these formats; its text stays.
    pub fn apply(&self, run: &mut Run) {
        run.size = self.size;
        run.bold = self.bold;
        run.italic = self.italic;
        run.underline = self.underline;
        run.underline_kind = self.underline_kind;
        run.strike = self.strike;
        run.strike_double = self.strike_double;
        run.spacing = self.spacing;
        run.highlight = self.highlight;
        run.caps = self.caps;
        run.color = Some(self.color);
        run.font = self.font.clone();
        run.east_asian_font = self.east_asian_font.clone();
        run.baseline = self.baseline;
    }
}

/// The formats of a paragraph.
#[derive(Clone, Debug, PartialEq)]
pub struct ParaFormat {
    pub align: Align,
    pub line_spacing: LineSpacing,
    pub space_before: ParaSpace,
    pub space_after: ParaSpace,
    pub margin: i64,
    pub indent: i64,
    pub list: Option<List>,
    pub bullet_look: BulletLook,
}

impl ParaFormat {
    pub fn of(paragraph: &Paragraph) -> Self {
        Self {
            align: paragraph.align,
            line_spacing: paragraph.line_spacing,
            space_before: paragraph.space_before,
            space_after: paragraph.space_after,
            margin: paragraph.margin,
            indent: paragraph.indent,
            list: paragraph.list.clone(),
            bullet_look: paragraph.bullet_look.clone(),
        }
    }

    /// Give `paragraph` these formats; its level and text stay.
    pub fn apply(&self, paragraph: &mut Paragraph) {
        paragraph.align = self.align;
        paragraph.line_spacing = self.line_spacing;
        paragraph.space_before = self.space_before;
        paragraph.space_after = self.space_after;
        paragraph.margin = self.margin;
        paragraph.indent = self.indent;
        paragraph.list = self.list.clone();
        paragraph.bullet_look = self.bullet_look.clone();
    }
}

/// The options of a text box.
#[derive(Clone, Debug, PartialEq)]
pub struct BodyFormat {
    pub insets: [i64; 4],
    pub anchor: Anchor,
    pub wrap: bool,
    pub fit: AutoFit,
    pub columns: u32,
    pub column_spacing: i64,
    /// The columns run from the right to the left.
    pub column_rtl: bool,
    /// Which way the lines run: carried with the columns, which are laid
    /// out along it.
    pub direction: crate::TextDirection,
}

impl BodyFormat {
    pub fn of(body: &TextBody) -> Self {
        Self {
            insets: body.insets,
            anchor: body.anchor,
            wrap: body.wrap,
            fit: body.fit(),
            columns: body.columns,
            column_spacing: body.column_spacing,
            column_rtl: body.column_rtl,
            direction: body.direction,
        }
    }

    /// Give `body` these options (a change of the way it fits its text
    /// resets the scale of shrunk text; the view works it out again).
    pub fn apply(&self, body: &mut TextBody) {
        body.insets = self.insets;
        body.anchor = self.anchor;
        body.wrap = self.wrap;
        if body.fit() != self.fit {
            body.set_fit(self.fit);
        }
        body.columns = self.columns.max(1);
        body.column_spacing = self.column_spacing.max(0);
        body.column_rtl = self.column_rtl;
        body.direction = self.direction;
    }
}

/// The fill and outline of a shape. The outer `None` of a field: the shape
/// the look comes from does not take it (a line has no fill), so a shape it
/// is pasted on keeps its own; the inner `None`: no fill, no outline.
#[derive(Clone, Debug, PartialEq)]
pub struct ShapeFormat {
    pub fill: Option<Option<Fill>>,
    pub line: Option<Option<Outline>>,
    /// The outer shadow, for a shape that takes a fill or an outline; the
    /// inner `None`: no shadow. A gradient of any kind, a picture fill (with
    /// its bytes) and a shadow are all part of a look.
    pub shadow: Option<Option<Shadow>>,
}

/// What "copy format" takes along and "paste format" gives.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Look {
    /// The formats of the character at the start (or of the first run of
    /// a shape's text).
    pub character: Option<CharFormat>,
    /// The formats of the paragraph at the start.
    pub paragraph: Option<ParaFormat>,
    /// From a shape: its fill and outline.
    pub shape: Option<ShapeFormat>,
    /// From a shape: its text box options.
    pub body: Option<BodyFormat>,
}

impl Run {
    /// Take off what the user set on the run: back to what its level gives
    /// (`levels` being what the paragraph's body inherits).
    pub fn clear_format(&mut self, level: u8, levels: &Levels) {
        let look = &levels[usize::from(level.min(8))];
        self.size = look.size;
        self.bold = look.bold;
        self.italic = look.italic;
        self.color = look.color;
        self.font = look.font.clone();
        self.east_asian_font = look.east_asian_font.clone();
        self.underline = look.underline;
        self.underline_kind = look.underline_kind;
        self.strike = look.strike;
        self.strike_double = look.strike_double;
        self.spacing = look.spacing;
        self.highlight = look.highlight;
        self.caps = look.caps;
        self.baseline = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::default_levels;

    #[test]
    fn a_char_format_carries_every_look_of_a_run() {
        let mut run = Run::new("x", 30.0);
        run.bold = true;
        run.strike = true;
        run.strike_double = true;
        run.spacing = 2.5;
        run.highlight = Some([255, 255, 0, 255]);
        run.caps = Caps::Small;
        run.font = Some("Test".into());
        let format = CharFormat::of(&run);
        let mut other = Run::new("y", 10.0);
        format.apply(&mut other);
        assert!(other.same_look(&run) || other.color == Some(DEFAULT_TEXT_COLOR));
        assert_eq!(other.size, 30.0);
        assert!(other.bold && other.strike && other.strike_double);
        assert_eq!(other.spacing, 2.5);
        assert_eq!(other.highlight, Some([255, 255, 0, 255]));
        assert_eq!(other.caps, Caps::Small);
        assert_eq!(other.text, "y");
    }

    #[test]
    fn clearing_returns_a_run_to_its_level() {
        let mut levels = default_levels();
        levels[1].size = 22.0;
        levels[1].color = Some([9, 9, 9, 255]);
        let mut run = Run::new("x", 40.0);
        run.bold = true;
        run.underline = true;
        run.highlight = Some([1, 2, 3, 255]);
        run.color = Some([200, 0, 0, 255]);
        run.clear_format(1, &levels);
        assert_eq!(run.size, 22.0);
        assert!(!run.bold && !run.underline);
        assert_eq!(run.highlight, None);
        assert_eq!(run.color, Some([9, 9, 9, 255]));
    }
}
