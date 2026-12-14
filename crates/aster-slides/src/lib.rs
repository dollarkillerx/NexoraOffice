//! The Slides document model.
//!
//! A [`Presentation`] is a slide size and a list of [`Slide`]s; a slide is a
//! list of [`Shape`]s in drawing order, already placed: what a slide inherits
//! from its layout and master (placeholder positions, text sizes, bullets,
//! shapes drawn on every slide) has been resolved by the reader. Positions
//! and sizes are in EMU (English Metric Units, 914,400 per inch, 12,700 per
//! point), the unit of the file format; text sizes are in points.
//!
//! It models what is needed to show a slide as it looks: the background,
//! shapes with their fills and outlines, text with its colours and fonts,
//! pictures and tables, and the speaker notes. Colours are final: theme
//! colours and their modifiers have been worked out by the reader. Charts,
//! diagrams and other graphics are recorded only as "something is here".
//! Shape geometry is meant to move to `aster-drawing` once that crate exists
//! (Phase 4 of the plan).
//!
//! Slides, shapes, paragraphs and runs read from a file carry where they came
//! from ([`SlideSource`], [`ShapeSource`], [`ParaSource`], [`RunSource`]):
//! the XML as written and the model as read ([`link`] has the links on runs
//! and shapes, and the ids of slides they point at). Saving compares the model with
//! what was read and writes back as written whatever did not change. Text
//! bodies also carry what each outline level inherits ([`LevelLook`]), so a
//! paragraph moved to another level looks as that level does. [`edit`] has
//! the text edits.
//!
//! The deck as a whole is in [`deck`] (a slide's own background, hiding the
//! layout's graphics, the slide size), [`footers`] (date, footer and slide
//! number placeholders), [`fields`] (what slide number and date fields show)
//! and [`import`] (a slide copied from another presentation).
//!
//! Nothing here reads files; `aster-ooxml` turns PPTX packages into this
//! model. Nothing here knows about the GUI toolkit either.

pub mod animate;
pub mod behave;
mod case;
pub mod clip;
pub mod connect;
pub mod deck;
pub mod edit;
pub mod fields;
pub mod fill;
pub mod fill_set;
pub mod footers;
pub mod format;
pub mod group;
pub mod import;
pub mod layout;
pub mod link;
pub mod picture;
pub mod show;
pub mod table;
pub mod table_borders;
pub mod table_cells;
pub mod table_options;

pub use connect::Connection;
pub use fill::{Gradient, GradientPath, PictureFill, PictureMode, Shadow, Tile};
pub use fill_set::{FocusPlace, GradientKind, ShadowPreset};
pub use group::{Group, GroupSource, Object, Order, Pose};
pub use link::{Link, LinkError, LinkKind};
pub use picture::{PictureLook, Recolour};
pub use show::{
    AnimationCount, AnimationLock, Direction, Effect, EffectClass, Scope, Start, Step, Transition,
    TransitionKind,
};
pub use table::{CellRange, CellStyle, PartLook, StylePart, TableFlags, TableSource, TableStyle};
pub use table_borders::{EdgeKind, EdgeState, Edges};
pub use table_options::{CellDirection, TableOption, TableStyleChoice};
pub mod text_clip;
pub mod text_props;

pub use case::LEVEL_STEP;
pub use text_props::{AutoFit, BulletLook, BulletSize, Caps, CaseChange, UnderlineKind};

use std::sync::Arc;

/// EMU per point.
pub const EMU_PER_POINT: f64 = 12_700.0;
/// EMU per inch.
pub const EMU_PER_INCH: f64 = 914_400.0;
/// The size of a new 16:9 PowerPoint slide: 13.333 by 7.5 inches.
pub const DEFAULT_SIZE: (i64, i64) = (12_192_000, 6_858_000);
/// Text size when nothing says otherwise.
pub const DEFAULT_TEXT_POINTS: f32 = 18.0;

pub use aster_shapes::{Arrow, ArrowKind, ArrowSize, CustomPath, Dash, LineCap, LineJoin};

/// Red, green, blue, alpha.
pub type Rgba = [u8; 4];

/// How an area is painted.
#[derive(Clone, Debug, PartialEq)]
pub enum Fill {
    Solid(Rgba),
    /// Linear or path gradient.
    Gradient(Gradient),
    /// A picture, stretched or tiled.
    Picture(PictureFill),
}

impl Fill {
    /// A linear gradient from stops (position 0 to 1, colour) in a
    /// direction in degrees, clockwise from left to right.
    pub fn linear(stops: Vec<(f32, Rgba)>, angle: f64) -> Fill {
        Fill::Gradient(Gradient::linear(stops, angle))
    }

    /// The colour that best stands for the fill: a gradient's first stop.
    pub fn main_color(&self) -> Option<Rgba> {
        match self {
            Fill::Solid(color) => Some(*color),
            Fill::Gradient(gradient) => gradient.stops.first().map(|(_, color)| *color),
            Fill::Picture(_) => None,
        }
    }
}

/// A picture: the file's own bytes (PNG, JPEG or another format), decoded
/// when drawn, and how much is cropped off each side.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picture {
    pub image: std::sync::Arc<[u8]>,
    /// Shares of the picture cut off the left, top, right and bottom
    /// (negative: a margin); see [`picture`].
    pub crop: [f64; 4],
    /// What the file says about its colours (transparency, brightness,
    /// contrast, recolouring).
    pub look: PictureLook,
    /// `a:picLocks noChangeAspect`: resizing by a corner keeps the ratio
    /// (Shift gives it up).
    pub lock_aspect: bool,
}

/// A line around a shape or along a table cell's edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outline {
    pub color: Rgba,
    /// EMU.
    pub width: i64,
    /// Solid, dotted or dashed (`a:prstDash`).
    pub dash: Dash,
    /// The arrowheads at the start and at the end of a line or open path
    /// (`a:headEnd`, `a:tailEnd`); none on a table cell's edge.
    pub head: Option<Arrow>,
    pub tail: Option<Arrow>,
    /// How its ends and its corners look (`cap`, `a:round`, `a:bevel`,
    /// `a:miter`). A compound line (`cmpd`) is drawn as a single one.
    pub cap: LineCap,
    pub join: LineJoin,
}

impl Outline {
    /// A solid line without arrowheads.
    pub const fn new(color: Rgba, width: i64) -> Self {
        Self {
            color,
            width,
            dash: Dash::Solid,
            head: None,
            tail: None,
            cap: LineCap::Flat,
            join: LineJoin::Round,
        }
    }
}

impl Default for Outline {
    /// One point, black, solid.
    fn default() -> Self {
        Self::new([0, 0, 0, 0xFF], 12_700)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Presentation {
    /// Slide width and height in EMU.
    pub size: (i64, i64),
    pub slides: Vec<Slide>,
    /// The layouts a new slide can take, in the order the masters list them.
    pub layouts: Vec<Layout>,
    /// The East Asian language the file's text is marked with (`ja-JP`,
    /// `zh-CN` ...), for text typed here.
    pub east_asian_language: Option<String>,
    /// How the slides, layouts and masters of the file were moved and
    /// scaled by changes of the slide size since it was read (see
    /// [`deck`]): the saver applies it to the parts it keeps.
    pub size_map: deck::SizeMap,
    /// The number of the first slide (`firstSlideNum`), 1 unless the file
    /// says otherwise.
    pub first_slide_number: u32,
    /// Whether the date, footer and slide number show on slides that use a
    /// title layout (`showSpecialPlsOnTitleSld`, true unless the file says
    /// otherwise).
    pub show_special_on_title: bool,
    /// The drawing guides of the file (see [`guides`]).
    pub guides: Vec<guides::Guide>,
}

impl Default for Presentation {
    fn default() -> Self {
        Self {
            size: DEFAULT_SIZE,
            slides: Vec::new(),
            layouts: Vec::new(),
            east_asian_language: None,
            size_map: deck::SizeMap::default(),
            first_slide_number: 1,
            show_special_on_title: true,
            guides: Vec::new(),
        }
    }
}

impl Presentation {
    /// The typefaces the presentation uses, in the order they first show:
    /// those of the runs of its slides' own shapes and table cells and of
    /// the levels they inherit (which is where the theme's major and minor
    /// fonts come in), East Asian ones after the Latin of the same text.
    pub fn used_fonts(&self) -> Vec<String> {
        let mut fonts: Vec<String> = Vec::new();
        let mut add = |name: &Option<String>| {
            if let Some(name) = name.as_ref().filter(|n| !n.trim().is_empty())
                && !fonts.contains(name)
            {
                fonts.push(name.clone());
            }
        };
        let mut body = |body: &TextBody| {
            if let Some(levels) = &body.levels {
                for level in levels.iter().take(1) {
                    add(&level.font);
                    add(&level.east_asian_font);
                }
            }
            for paragraph in &body.paragraphs {
                for run in &paragraph.runs {
                    add(&run.font);
                    add(&run.east_asian_font);
                }
            }
        };
        for slide in &self.slides {
            for shape in slide.shapes.iter().filter(|s| !s.inherited) {
                if let Some(text) = &shape.text {
                    body(text);
                }
                if let Some(table) = &shape.table {
                    for cell in table.rows.iter().flat_map(|r| &r.cells) {
                        if let Some(text) = &cell.text {
                            body(text);
                        }
                    }
                }
            }
        }
        fonts
    }
}

/// A slide layout of the presentation.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    /// As the file names it: `Title Slide`, `Title and Content`.
    pub name: String,
    /// Its part, `ppt/slideLayouts/slideLayout1.xml`.
    pub part: String,
    /// A new slide on this layout: its placeholders empty, the layout's and
    /// master's shapes behind them.
    pub slide: Slide,
    /// The layout's `type` (`title`, `obj`, `twoObj` ...), if it has one.
    pub kind: Option<String>,
    /// The layout's date, footer and slide number placeholders as a slide
    /// on it gets them: frame, look and what they say. They are not among
    /// the placeholders of [`Layout::slide`], since a new slide has none.
    pub footers: Vec<Shape>,
    /// What the layout's `hf` element (or else its master's) lets show.
    pub hf: footers::HeaderFooter,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Slide {
    /// In drawing order: layout and master shapes first.
    pub shapes: Vec<Shape>,
    /// The groups of its own shapes (see [`group`]); the shapes of a group
    /// are next to each other in `shapes`.
    pub groups: Vec<Group>,
    /// Skipped in a slide show.
    pub hidden: bool,
    /// Its own, its layout's or its master's; `None` for white.
    pub background: Option<Fill>,
    /// The speaker notes, one paragraph per line.
    pub notes: Option<String>,
    /// Where it was read from; `None` for a slide added since.
    pub source: Option<Arc<SlideSource>>,
    /// Index into [`Presentation::layouts`].
    pub layout: Option<usize>,
    /// How shapes and text boxes inserted on this slide look.
    pub look: Arc<SlideLook>,
    /// How the show changes to this slide (`p:transition`).
    pub transition: Option<Transition>,
    /// The click steps of its main animation sequence (`p:timing`), as
    /// read; edited by the commands of [`animate`] (and by taking them
    /// away). See [`show`].
    pub animation: Vec<Step>,
    /// Why the animations of this slide cannot be edited (its timing is
    /// built in a way saving would not keep); `None`: they can. Set when
    /// the slide is read.
    pub animation_lock: Option<AnimationLock>,
    /// `background` is the slide's own (`p:bg`), not its layout's or
    /// master's.
    pub background_own: bool,
    /// "Hide background graphics" (`showMasterSp="0"`): the shapes of the
    /// layout and master are not drawn, and `shapes` has none of them.
    pub hide_background_graphics: bool,
    /// Names the slide for the links that point at it, and stays the same
    /// while slides move; 0 for a slide not given one yet (see
    /// [`Presentation::assign_slide_ids`]).
    pub id: u64,
}

/// A slide as read from its part.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct SlideSource {
    /// The part, `ppt/slides/slide3.xml`.
    pub part: String,
    /// The [`ShapeSource::index`] of each of its own shapes, in order.
    pub shapes: Vec<u32>,
    /// The [`GroupSource::index`] of each of its groups, in order.
    pub groups: Vec<u32>,
    /// The speaker notes as read.
    pub notes: Option<String>,
    /// A copy of that slide, to be written as a new part.
    pub copy: bool,
    /// Its own background as read: `None` when the part has no `p:bg`,
    /// `Some(None)` for one that draws nothing.
    pub own_background: Option<Option<Fill>>,
}

/// The theme colours and text styles a slide gives new shapes.
#[derive(Clone, Debug, PartialEq)]
pub struct SlideLook {
    /// A new shape's fill (`accent1`), outline (`accent1` darker) and text
    /// (`lt1`).
    pub accent: Rgba,
    pub accent_line: Rgba,
    pub on_accent: Rgba,
    /// What text in a new text box inherits, by level.
    pub text: Arc<Levels>,
}

impl Default for SlideLook {
    fn default() -> Self {
        Self {
            accent: [0x44, 0x72, 0xC4, 0xFF],
            accent_line: [0x2F, 0x52, 0x8F, 0xFF],
            on_accent: [0xFF, 0xFF, 0xFF, 0xFF],
            text: Arc::new(default_levels()),
        }
    }
}

/// What a paragraph at each outline level inherits.
pub type Levels = [LevelLook; 9];

/// The look a paragraph at one outline level has when it sets nothing
/// itself: from the shape's list style, the placeholders it inherits from,
/// the master's text styles and the presentation's defaults.
#[derive(Clone, Debug, PartialEq)]
pub struct LevelLook {
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub color: Option<Rgba>,
    pub font: Option<String>,
    pub east_asian_font: Option<String>,
    pub align: Align,
    pub list: Option<List>,
    /// EMU.
    pub margin: i64,
    pub indent: i64,
    pub line_spacing: LineSpacing,
    pub space_before: ParaSpace,
    pub space_after: ParaSpace,
    /// The colour, size and typeface of its bullets.
    pub bullet: BulletLook,
    /// Character properties a level can give its runs: spacing in points,
    /// capitals, underline and its kind, strikethrough and double, highlight.
    pub spacing: f32,
    pub caps: Caps,
    pub underline: bool,
    pub underline_kind: UnderlineKind,
    pub strike: bool,
    pub strike_double: bool,
    pub highlight: Option<Rgba>,
}

impl Default for LevelLook {
    fn default() -> Self {
        Self {
            size: DEFAULT_TEXT_POINTS,
            bold: false,
            italic: false,
            color: None,
            font: None,
            east_asian_font: None,
            align: Align::Left,
            list: None,
            margin: 0,
            indent: 0,
            line_spacing: LineSpacing::default(),
            space_before: ParaSpace::default(),
            space_after: ParaSpace::default(),
            bullet: BulletLook::default(),
            spacing: 0.0,
            caps: Caps::None,
            underline: false,
            underline_kind: UnderlineKind::default(),
            strike: false,
            strike_double: false,
            highlight: None,
        }
    }
}

/// The distance between the lines of a paragraph.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LineSpacing {
    /// A share of the single spacing of the text: 1.0 is single, 1.5 one
    /// and a half lines.
    Percent(f32),
    /// Exactly this many points from line to line.
    Points(f32),
}

impl Default for LineSpacing {
    fn default() -> Self {
        LineSpacing::Percent(1.0)
    }
}

/// The space before or after a paragraph.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ParaSpace {
    Points(f32),
    /// A share of the text size of the paragraph: 0.2 is 20 percent.
    Percent(f32),
}

impl Default for ParaSpace {
    fn default() -> Self {
        ParaSpace::Points(0.0)
    }
}

impl ParaSpace {
    /// The space in points for text of `size` points.
    pub fn points(self, size: f32) -> f32 {
        match self {
            ParaSpace::Points(points) => points,
            ParaSpace::Percent(share) => share * size,
        }
        .max(0.0)
    }
}

/// Nine levels with nothing set.
pub fn default_levels() -> Levels {
    std::array::from_fn(|_| LevelLook::default())
}

/// A bullet or numbering scheme.
#[derive(Clone, Debug, PartialEq)]
pub enum List {
    /// A character, such as `•`.
    Char(String),
    /// Automatic numbers: the scheme as the file names it (`arabicPeriod`,
    /// `romanUcPeriod` ...) and the first number.
    Number(String, u32),
}

impl List {
    /// The mark of the `n`th paragraph (from 0) of a run of this list.
    pub fn mark(&self, n: u32) -> String {
        match self {
            List::Char(c) => c.clone(),
            List::Number(scheme, start) => number_mark(scheme, start.saturating_add(n)),
        }
    }
}

/// An automatic number in a PowerPoint numbering scheme.
pub fn number_mark(scheme: &str, n: u32) -> String {
    if let Some(mark) = east_asian_mark(scheme, n) {
        return mark;
    }
    let (digits, rest) = if let Some(rest) = scheme.strip_prefix("arabic") {
        (n.to_string(), rest)
    } else if let Some(rest) = scheme.strip_prefix("alphaLc") {
        (alpha(n).to_lowercase(), rest)
    } else if let Some(rest) = scheme.strip_prefix("alphaUc") {
        (alpha(n), rest)
    } else if let Some(rest) = scheme.strip_prefix("romanLc") {
        (roman(n).to_lowercase(), rest)
    } else if let Some(rest) = scheme.strip_prefix("romanUc") {
        (roman(n), rest)
    } else {
        (n.to_string(), "Period")
    };
    match rest {
        "ParenR" => format!("{digits})"),
        "ParenBoth" => format!("({digits})"),
        "Plain" => digits,
        "Minus" | "1Minus" | "2Minus" => format!("- {digits} -"),
        _ => format!("{digits}."),
    }
}

/// The schemes of East Asian text and the circled numbers. The Chinese
/// ones stand for the numbering PowerPoint's Chinese interface offers
/// ("一、二、三、"); the Japanese-Korean ones are drawn the same way.
fn east_asian_mark(scheme: &str, n: u32) -> Option<String> {
    let circled = |first: u32| {
        (1..=10)
            .contains(&n)
            .then(|| char::from_u32(first + n - 1))
            .flatten()
            .map(String::from)
    };
    match scheme {
        "circleNumDbPlain" => (1..=20)
            .contains(&n)
            .then(|| char::from_u32(0x2460 + n - 1))
            .flatten()
            .map(String::from)
            .or_else(|| Some(n.to_string())),
        // Dingbat circled digits: white, and white on black.
        "circleNumWdWhitePlain" => circled(0x2780).or_else(|| Some(n.to_string())),
        "circleNumWdBlackPlain" => circled(0x278A).or_else(|| Some(n.to_string())),
        "arabicDbPeriod" => Some(format!("{}\u{FF0E}", full_width(n))),
        "arabicDbPlain" => Some(full_width(n)),
        "ea1JpnChsDbPeriod" => Some(format!("{}\u{3001}", chinese(n))),
        "ea1ChsPeriod" | "ea1ChtPeriod" | "ea1JpnKorPeriod" => Some(format!("{}.", chinese(n))),
        "ea1ChsPlain" | "ea1ChtPlain" | "ea1JpnKorPlain" => Some(chinese(n)),
        _ if scheme.starts_with("circleNum") => Some(n.to_string()),
        _ => None,
    }
}

fn full_width(n: u32) -> String {
    n.to_string()
        .chars()
        .filter_map(|c| char::from_u32(0xFF10 + c.to_digit(10)?))
        .collect()
}

/// A number in Chinese numerals: 十, 十一, 二十, 一百〇一 ... up to 9999;
/// bigger ones stay in digits.
fn chinese(n: u32) -> String {
    const DIGITS: [char; 10] = ['〇', '一', '二', '三', '四', '五', '六', '七', '八', '九'];
    if n == 0 {
        return "〇".to_owned();
    }
    if n > 9_999 {
        return n.to_string();
    }
    let places = [
        (1_000, Some('千')),
        (100, Some('百')),
        (10, Some('十')),
        (1, None),
    ];
    let mut out = String::new();
    let mut rest = n;
    let mut zero = false;
    for (value, unit) in places {
        let digit = rest / value;
        rest %= value;
        if digit == 0 {
            zero = !out.is_empty();
            continue;
        }
        if zero {
            out.push('〇');
            zero = false;
        }
        // 10 to 19 are 十, 十一 ... without a one in front.
        if !(value == 10 && digit == 1 && out.is_empty()) {
            out.push(DIGITS[digit as usize]);
        }
        out.extend(unit);
    }
    out
}

fn alpha(mut n: u32) -> String {
    let mut out = Vec::new();
    while n > 0 {
        n -= 1;
        out.push(b'A' + (n % 26) as u8);
        n /= 26;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

fn roman(mut n: u32) -> String {
    const TABLE: [(u32, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut out = String::new();
    for (value, letters) in TABLE {
        while n >= value {
            out.push_str(letters);
            n -= value;
        }
    }
    out
}

impl Slide {
    /// The text of the title placeholder, or the first text on the slide.
    pub fn title(&self) -> Option<String> {
        let title = self
            .shapes
            .iter()
            .filter(|shape| !shape.inherited)
            .find(|shape| shape.role == Role::Title)
            .or_else(|| {
                self.shapes
                    .iter()
                    .filter(|shape| !shape.inherited)
                    .find(|shape| shape.text.as_ref().is_some_and(|t| !t.is_blank()))
            })?;
        let text = title.text.as_ref()?.plain_text();
        let line = text.lines().find(|line| !line.trim().is_empty())?.trim();
        (!line.is_empty()).then(|| line.to_owned())
    }

    /// All text on the slide, one paragraph per line.
    pub fn plain_text(&self) -> String {
        self.shapes
            .iter()
            .filter_map(|shape| shape.text.as_ref())
            .map(TextBody::plain_text)
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// A rectangle in EMU.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Frame {
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub height: i64,
}

impl Frame {
    pub const fn new(x: i64, y: i64, width: i64, height: i64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

/// What a shape is, for drawing its outline. The adjust values of a preset
/// are [`Shape::adjust`].
#[derive(Clone, Debug, PartialEq)]
pub enum Geometry {
    Rect,
    RoundRect,
    Ellipse,
    /// From the top-left to the bottom-right corner of the frame, before
    /// flipping.
    Line,
    /// Any other preset (`triangle`, `rightArrow`, ...), by its name. One
    /// that `aster-shapes` does not draw is drawn as its frame.
    Other(String),
    /// Custom geometry (`a:custGeom`): its paths, in a coordinate system of
    /// their own that is scaled into the frame.
    Custom(Arc<Vec<CustomPath>>),
}

impl Geometry {
    /// The name of the preset that draws it, for the shapes that have one.
    pub fn preset_name(&self) -> Option<&str> {
        match self {
            Geometry::Rect => Some("rect"),
            Geometry::RoundRect => Some("roundRect"),
            Geometry::Ellipse => Some("ellipse"),
            Geometry::Line => Some("line"),
            Geometry::Other(name) => Some(name),
            Geometry::Custom(_) => None,
        }
    }

    /// Whether it is a line, not an area: a straight line, or an elbow or
    /// curved connector. Such a shape has no fill and takes no text.
    pub fn is_line(&self) -> bool {
        match self {
            Geometry::Line => true,
            Geometry::Other(name) => aster_shapes::is_connector(name),
            _ => false,
        }
    }
}

/// Why the shape is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Title,
    /// Body text, subtitles, other placeholders.
    Body,
    /// Date, footer and slide number placeholders.
    Footer,
    /// A text box or an ordinary shape.
    Shape,
    Picture,
    Table,
    Chart,
    /// Diagrams, embedded objects, media.
    Graphic,
}

/// A placeholder's type (`title`, `body`, `subTitle` ...) and index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placeholder {
    pub kind: String,
    pub idx: Option<u32>,
}

/// A shape as read from its slide's part.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ShapeSource {
    /// Which shape of the part, counting `sp`, `cxnSp`, `pic` and
    /// `graphicFrame` elements in document order, through groups and the
    /// first choice of `AlternateContent`.
    pub index: u32,
    /// A copy of that shape: written as a new element with a new id.
    pub copy: bool,
    /// The frame as read.
    pub frame: Frame,
    /// The id the file gives the shape (`p:cNvPr id`), which animations name
    /// it by; 0 when unknown.
    pub id: u32,
    /// For a shape in a group: how the group's child coordinates map to
    /// the slide's, `slide = offset + child × scale`, as x scale, y scale,
    /// x offset, y offset, as read (it ignores the turn and flips of the
    /// group; see `child`). The saver uses it only for a shape in a group
    /// that has no [`Group`] of its own (inside an `AlternateContent`).
    pub group: Option<[f64; 4]>,
    /// For a shape in a group read as a [`Group`]: the transform in the
    /// element as read, in the group's child coordinates, and which group
    /// that was. Saving writes the element's transform again only where the
    /// model no longer is what this and the group make of it (see
    /// [`group`]).
    pub child: Option<Pose>,
    /// The group whose child space `child` is in (`None`: the slide).
    pub child_in: Option<u32>,
    /// The paragraphs of its text as read, in order.
    pub paragraphs: Vec<Arc<ParaSource>>,
    /// How its text body was set as read; `None` for a shape without one.
    pub body: Option<BodyLook>,
    /// Its fill, outline and turn as read: saving writes again what differs.
    pub look: LookSource,
    /// Its link as read.
    pub link: Option<Link>,
    /// The shapes its two ends were glued to as read (`a:stCxn` and
    /// `a:endCxn`): start and end.
    pub connections: [Option<Connection>; 2],
    /// The element is a connector (`p:cxnSp`), which is the only kind that
    /// can carry connections.
    pub connector: bool,
    /// The name of the preset in its own `a:prstGeom` as read; `None` for
    /// custom geometry and for a shape without geometry of its own.
    pub preset: Option<String>,
    /// For a picture: the image, crop and look as read.
    pub picture: Option<PictureSource>,
}

/// A picture as read: saving writes again what differs.
#[derive(Clone, Debug, PartialEq)]
pub struct PictureSource {
    pub image: Arc<[u8]>,
    pub crop: [f64; 4],
    pub look: PictureLook,
}

/// The fill, outline and turn of a shape as read.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct LookSource {
    pub fill: Option<Fill>,
    pub line: Option<Outline>,
    /// Clockwise, degrees.
    pub rotation: f64,
    pub flip_h: bool,
    pub flip_v: bool,
    /// The adjust values of its preset as read (see `Shape::adjust`).
    pub adjust: Vec<(String, f64)>,
    /// The outer shadow as read (its own or its style's).
    pub shadow: Option<Shadow>,
}

/// What of a text body, besides its paragraphs, can be changed and written
/// back: the vertical anchor, the scale "shrink text on overflow" sets,
/// the insets, wrapping, how the box fits its text and the columns.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodyLook {
    pub anchor: Anchor,
    pub font_scale: f32,
    pub line_reduction: f32,
    pub insets: [i64; 4],
    pub wrap: bool,
    pub fit: AutoFit,
    pub columns: u32,
    pub column_spacing: i64,
    pub column_rtl: bool,
    pub direction: TextDirection,
}

impl BodyLook {
    pub fn of(body: &TextBody) -> Self {
        Self {
            anchor: body.anchor,
            font_scale: body.font_scale,
            line_reduction: body.line_reduction,
            insets: body.insets,
            wrap: body.wrap,
            fit: body.fit(),
            columns: body.columns,
            column_spacing: body.column_spacing,
            column_rtl: body.column_rtl,
            direction: body.direction,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub frame: Frame,
    /// Clockwise, degrees.
    pub rotation: f64,
    pub flip_h: bool,
    pub flip_v: bool,
    pub geometry: Geometry,
    /// The adjust values of a preset (`a:gd name="adj" fmla="val 25000"`:
    /// name and number, 100000 being a whole), empty for the defaults.
    pub adjust: Vec<(String, f64)>,
    /// The rectangle text goes in for custom geometry (`a:rect`): its left,
    /// top, right and bottom edges as fractions of the frame. `None`: the
    /// whole frame (presets have their own, see `aster_shapes::text_insets`).
    pub text_rect: Option<[f64; 4]>,
    pub role: Role,
    /// What is inside its outline.
    pub fill: Option<Fill>,
    /// Its outline, if drawn: text boxes and placeholders have none unless
    /// the file gives them one.
    pub line: Option<Outline>,
    pub text: Option<TextBody>,
    /// For pictures.
    pub picture: Option<Picture>,
    /// For tables.
    pub table: Option<Table>,
    /// For charts the file has a model of (drawn from the values saved in
    /// the chart part).
    pub chart: Option<Arc<aster_sheets::chart::Chart>>,
    /// The outer shadow it casts (its own, or its style's).
    pub shadow: Option<Shadow>,
    /// Comes from the layout or the master, not from the slide itself.
    pub inherited: bool,
    /// For a placeholder: which one.
    pub placeholder: Option<Placeholder>,
    /// Where it was read from; `None` for a shape added since.
    pub source: Option<ShapeSource>,
    /// What a click on the shape does in the show.
    pub link: Option<Link>,
    /// The group it is directly in ([`Slide::groups`]); `None` on the slide
    /// itself. Its frame, turn and flips are where it is drawn.
    pub group: Option<u32>,
    /// What animation effects made here call the shape, when it has no id
    /// in the file (a shape added or copied since): 0 for none. It is
    /// unique on the slide and out of the range of the file's ids, and
    /// saving gives the shape its real id and the effects with it (see
    /// [`animate`]).
    pub anim_id: u32,
    /// What connections name the shape by: unique among the slide's own
    /// shapes (see [`connect`]), the id the file gave it when read; 0 for a
    /// shape not given one yet.
    pub uid: u32,
    /// For a line or connector: the shapes its start and its end stick to
    /// (see [`connect`]).
    pub connections: [Option<Connection>; 2],
}

impl Shape {
    pub fn new(frame: Frame, geometry: Geometry, role: Role) -> Self {
        Self {
            frame,
            rotation: 0.0,
            flip_h: false,
            flip_v: false,
            geometry,
            adjust: Vec::new(),
            text_rect: None,
            role,
            fill: None,
            line: None,
            text: None,
            picture: None,
            table: None,
            chart: None,
            shadow: None,
            inherited: false,
            placeholder: None,
            source: None,
            link: None,
            group: None,
            anim_id: 0,
            uid: 0,
            connections: [None, None],
        }
    }

    /// Whether text can be typed into it: a text box, a placeholder or an
    /// autoshape. Pictures, tables, charts and lines take none.
    pub fn takes_text(&self) -> bool {
        matches!(
            self.role,
            Role::Title | Role::Body | Role::Footer | Role::Shape
        ) && !self.geometry.is_line()
            && !self.inherited
    }
}

/// A table: column widths, and rows of cells. Every row has one cell per
/// column; cells covered by a merged neighbour are marked `merged`.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Table {
    /// EMU.
    pub columns: Vec<i64>,
    pub rows: Vec<TableRow>,
    /// Which parts of the style the table switches on.
    pub flags: TableFlags,
    /// The style with final colours; `None` for a table without one.
    pub style: Option<Arc<TableStyle>>,
    /// The style's id as the file names it.
    pub style_id: Option<String>,
    /// What cell text inherits at each level without the style's text look.
    pub base_levels: Option<Arc<Levels>>,
    /// For each column the column of the file it is; `None` for one added.
    pub column_origin: Vec<Option<u32>>,
    /// The table as read; `None` for a table made here.
    pub source: Option<Arc<TableSource>>,
    /// The styles the table can be given besides the one it has (those of
    /// the file's `tableStyles.xml`), with final colours; empty when the
    /// file has no other.
    pub styles: Arc<Vec<TableStyleChoice>>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct TableRow {
    /// EMU; the least height, rows grow to fit their text.
    pub height: i64,
    pub cells: Vec<TableCell>,
    /// The row of the file it is; `None` for one added.
    pub origin: Option<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TableCell {
    pub text: Option<TextBody>,
    pub fill: Option<Fill>,
    /// Left, top, right, bottom.
    pub borders: [Option<Outline>; 4],
    /// Columns and rows this cell spans, at least 1.
    pub span: (u32, u32),
    /// Covered by a cell to its left or above that spans over it.
    pub merged: bool,
    /// What the cell sets itself: `None` takes the table style's fill,
    /// `Some(None)` is no fill, `Some(Some(_))` a fill. `fill` is what shows.
    pub own_fill: Option<Option<Fill>>,
    /// Which of its edges the cell sets itself (left, top, right, bottom).
    pub own_borders: [bool; 4],
    /// The row and column of the file it is; `None` for a cell added.
    pub origin: Option<(u32, u32)>,
    /// The diagonal lines across the cell: top left to bottom right, then
    /// bottom left to top right (`a:lnTlToBr`, `a:lnBlToTr`). A table style
    /// gives none.
    pub diagonals: [Option<Outline>; 2],
    /// Which way the cell's text runs (`vert` of `a:tcPr`).
    pub direction: CellDirection,
}

impl Default for TableCell {
    fn default() -> Self {
        Self {
            text: None,
            fill: None,
            borders: [None; 4],
            span: (1, 1),
            merged: false,
            own_fill: None,
            own_borders: [false; 4],
            origin: None,
            diagonals: [None; 2],
            direction: CellDirection::Horizontal,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Anchor {
    #[default]
    Top,
    Middle,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextBody {
    pub paragraphs: Vec<Paragraph>,
    /// Left, top, right, bottom, EMU.
    pub insets: [i64; 4],
    pub anchor: Anchor,
    /// Lines wrap at the frame's width.
    pub wrap: bool,
    /// "Shrink text on overflow": the file's own scale for the text, 1.0 for
    /// none.
    pub font_scale: f32,
    /// "Shrink text on overflow" is on (its own or its placeholder's): the
    /// scale is worked out again when the text changes.
    pub shrink: bool,
    /// What that takes off the line spacing, as a share of single spacing
    /// (0.1 is ten points of percent), 0 for none.
    pub line_reduction: f32,
    /// "Resize shape to fit text": the shape grows and shrinks with it.
    pub grow: bool,
    /// What its paragraphs inherit at each level; `None` where nothing
    /// was worked out (table cells).
    pub levels: Option<Arc<Levels>>,
    /// The number of columns the text runs in (`numCol`), at least 1, and
    /// the space between them, EMU (`spcCol`).
    pub columns: u32,
    pub column_spacing: i64,
    /// The columns run from the right to the left (`rtlCol`).
    pub column_rtl: bool,
    /// The colour of linked text: the theme's hyperlink colour.
    pub link_color: Rgba,
    /// Which way the lines run (`vert` of `a:bodyPr`).
    pub direction: TextDirection,
}

/// Which way the lines of a text body run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TextDirection {
    /// `horz`.
    #[default]
    Horizontal,
    /// `vert`: the body turned a quarter clockwise, lines run down the
    /// shape from its right side to its left.
    Down,
    /// `vert270`: turned a quarter anticlockwise, lines run up.
    Up,
    /// `eaVert`: East Asian vertical text. Lines run down and stack from the
    /// right to the left like `Down`, but Han characters, kana, hangul and
    /// full-width forms stand upright; Latin letters and digits lie on
    /// their side.
    EastAsian,
    /// `wordArtVert`: every character upright, one under the other; lines
    /// stack from the left to the right.
    Stacked,
    /// `mongolianVert`: lines run down like `Down` (letters on their side)
    /// but stack from the left to the right.
    Mongolian,
    /// `wordArtVertRtl`: like `Stacked`, but lines stack from the right to
    /// the left.
    StackedRtl,
}

impl TextDirection {
    /// The direction a `vert` value names; unknown names are horizontal.
    pub fn from_name(name: &str) -> TextDirection {
        match name.trim() {
            "vert" => TextDirection::Down,
            "vert270" => TextDirection::Up,
            "eaVert" => TextDirection::EastAsian,
            "wordArtVert" => TextDirection::Stacked,
            "wordArtVertRtl" => TextDirection::StackedRtl,
            "mongolianVert" => TextDirection::Mongolian,
            _ => TextDirection::Horizontal,
        }
    }

    /// The value of the `vert` attribute.
    pub fn name(self) -> &'static str {
        match self {
            TextDirection::Horizontal => "horz",
            TextDirection::Down => "vert",
            TextDirection::Up => "vert270",
            TextDirection::EastAsian => "eaVert",
            TextDirection::Stacked => "wordArtVert",
            TextDirection::StackedRtl => "wordArtVertRtl",
            TextDirection::Mongolian => "mongolianVert",
        }
    }

    /// The text body is turned by a quarter: its lines run along the
    /// shape's height.
    pub fn is_vertical(self) -> bool {
        self != TextDirection::Horizontal
    }

    /// Every character stands upright, one under the other (`wordArtVert`
    /// and its right to left form).
    pub fn is_stacked(self) -> bool {
        matches!(self, TextDirection::Stacked | TextDirection::StackedRtl)
    }

    /// The turn of the body, degrees clockwise, for the directions that are
    /// a plain quarter turn of a horizontal body (`Down`, `Up`; the others
    /// that run down stack their lines the other way round or turn single
    /// characters back, which the view does).
    pub fn degrees(self) -> f64 {
        match self {
            TextDirection::Horizontal => 0.0,
            TextDirection::Up => 270.0,
            _ => 90.0,
        }
    }
}

/// Office's hyperlink colour, for text without a theme.
pub const DEFAULT_LINK_COLOR: Rgba = [0x05, 0x63, 0xC1, 0xFF];

impl Default for TextBody {
    fn default() -> Self {
        Self {
            paragraphs: Vec::new(),
            // PowerPoint's defaults: 0.1 inch left and right, 0.05 top and
            // bottom.
            insets: [91_440, 45_720, 91_440, 45_720],
            anchor: Anchor::Top,
            wrap: true,
            font_scale: 1.0,
            shrink: false,
            line_reduction: 0.0,
            grow: false,
            levels: None,
            columns: 1,
            column_spacing: 0,
            column_rtl: false,
            link_color: DEFAULT_LINK_COLOR,
            direction: TextDirection::Horizontal,
        }
    }
}

impl TextBody {
    /// How the box fits its text.
    pub fn fit(&self) -> AutoFit {
        if self.grow {
            AutoFit::Grow
        } else if self.shrink {
            AutoFit::Shrink
        } else {
            AutoFit::None
        }
    }

    /// Set how the box fits its text. Shrinking starts at no scale (the
    /// view works the scale out); the others take the scale off.
    pub fn set_fit(&mut self, fit: AutoFit) {
        self.grow = fit == AutoFit::Grow;
        self.shrink = fit == AutoFit::Shrink;
        self.font_scale = 1.0;
        self.line_reduction = 0.0;
    }

    pub fn plain_text(&self) -> String {
        self.paragraphs
            .iter()
            .map(Paragraph::text)
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn is_blank(&self) -> bool {
        self.paragraphs
            .iter()
            .all(|p| p.runs.iter().all(|r| r.text.trim().is_empty()))
    }

    /// Nothing typed at all: an empty placeholder shows its prompt.
    pub fn is_empty(&self) -> bool {
        self.paragraphs
            .iter()
            .all(|p| p.runs.iter().all(|r| r.text.is_empty()))
    }

    /// The level looks, or nine with nothing set.
    pub fn level_looks(&self) -> Arc<Levels> {
        self.levels
            .clone()
            .unwrap_or_else(|| Arc::new(default_levels()))
    }

    /// Work out each paragraph's bullet from its list: numbers count up
    /// through paragraphs of the same level and restart under a new parent
    /// or after a paragraph of that level without numbers. Paragraphs
    /// without text show no bullet.
    pub fn renumber(&mut self) {
        let mut numbers = [0u32; 9];
        // The scheme and first number of the numbering going at each level:
        // another scheme or first number starts a new one.
        let mut going: [Option<List>; 9] = Default::default();
        for paragraph in &mut self.paragraphs {
            let lvl = usize::from(paragraph.level.min(8));
            let has_text = paragraph.runs.iter().any(|r| !r.text.trim().is_empty());
            paragraph.bullet = match &paragraph.list {
                _ if !has_text => None,
                Some(list @ List::Number(..)) => {
                    if going[lvl].as_ref() != Some(list) {
                        numbers[lvl] = 0;
                        going[lvl] = Some(list.clone());
                    }
                    let mark = list.mark(numbers[lvl]);
                    numbers[lvl] += 1;
                    Some(mark)
                }
                Some(list) => {
                    numbers[lvl] = 0;
                    going[lvl] = None;
                    Some(list.mark(0))
                }
                None => {
                    numbers[lvl] = 0;
                    going[lvl] = None;
                    None
                }
            };
            for deeper in numbers.iter_mut().skip(lvl + 1) {
                *deeper = 0;
            }
            for deeper in going.iter_mut().skip(lvl + 1) {
                *deeper = None;
            }
        }
    }
}

/// A paragraph as read: its XML, its properties and end mark as written,
/// what the paragraph looked like, and which of its looks it set itself.
#[derive(Clone, Debug, PartialEq)]
pub struct ParaSource {
    /// The `<a:p>` element.
    pub xml: String,
    /// Its `<a:pPr>` and `<a:endParaRPr>` elements, empty when missing.
    pub props: String,
    pub end: String,
    /// As read, without sources.
    pub original: Paragraph,
    /// The sources of the runs of `original`, in order (the paragraph's end
    /// mark not among them): which of their looks they set themselves.
    pub runs: Vec<Arc<RunSource>>,
    /// It sets its own alignment, list, margin and indent.
    pub own_align: bool,
    pub own_list: bool,
    pub own_margin: bool,
    pub own_indent: bool,
    /// It sets its own line spacing and the space before and after.
    pub own_line: bool,
    pub own_before: bool,
    pub own_after: bool,
}

/// A run as read.
#[derive(Clone, Debug, PartialEq)]
pub struct RunSource {
    /// The `<a:r>`, `<a:fld>` or `<a:br>` element; empty for a run made
    /// from a paragraph's end mark.
    pub xml: String,
    /// Its properties element (`<a:rPr>`, or the `<a:endParaRPr>` it was
    /// made from), empty when missing.
    pub props: String,
    /// As read, without a source.
    pub original: Run,
    /// It sets its own size, bold, italic and colour.
    pub own_size: bool,
    pub own_bold: bool,
    pub own_italic: bool,
    pub own_color: bool,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Paragraph {
    pub runs: Vec<Run>,
    pub align: Align,
    /// Outline level, 0 to 8.
    pub level: u8,
    /// The bullet character, if any.
    pub bullet: Option<String>,
    /// Left margin of the text and indent of the first line (negative for a
    /// hanging bullet), EMU.
    pub margin: i64,
    pub indent: i64,
    pub line_spacing: LineSpacing,
    pub space_before: ParaSpace,
    pub space_after: ParaSpace,
    /// Size of an empty paragraph's line, points.
    pub end_size: f32,
    /// Its bullet or numbering scheme; `bullet` is worked out from it.
    pub list: Option<List>,
    /// The colour, size and typeface of the bullet.
    pub bullet_look: BulletLook,
    /// How text typed at the end of an empty paragraph looks (no text).
    pub end: Run,
    /// Where it was read from; `None` for a paragraph made here.
    pub source: Option<Arc<ParaSource>>,
}

impl Paragraph {
    pub fn text(&self) -> String {
        self.runs.iter().map(|run| run.text.as_str()).collect()
    }

    /// Its length in bytes.
    pub fn len(&self) -> usize {
        self.runs.iter().map(|run| run.text.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.runs.iter().all(|run| run.text.is_empty())
    }

    /// The same text and looks, whatever the sources.
    pub fn same_as(&self, other: &Paragraph) -> bool {
        self.align == other.align
            && self.level == other.level
            && self.list == other.list
            && self.bullet_look == other.bullet_look
            && self.margin == other.margin
            && self.indent == other.indent
            && self.line_spacing == other.line_spacing
            && self.space_before == other.space_before
            && self.space_after == other.space_after
            && self.runs.len() == other.runs.len()
            && self
                .runs
                .iter()
                .zip(&other.runs)
                .all(|(a, b)| a.text == b.text && a.same_look(b))
    }

    /// Put the paragraph at outline level `level`, taking that level's
    /// looks where neither it nor its runs set their own.
    pub fn set_level(&mut self, level: u8, levels: &Levels) {
        let level = level.min(8);
        let look = &levels[usize::from(level)];
        let own = self.source.clone();
        let own = own.as_deref();
        // The faces the runs had from the level they leave go with it.
        let was = &levels[usize::from(self.level.min(8))];
        for run in self.runs.iter_mut().chain(std::iter::once(&mut self.end)) {
            if run.font == was.font {
                run.font = look.font.clone();
            }
            if run.east_asian_font == was.east_asian_font {
                run.east_asian_font = look.east_asian_font.clone();
            }
        }
        self.level = level;
        if !own.is_some_and(|s| s.own_align) {
            self.align = look.align;
        }
        if !own.is_some_and(|s| s.own_list) {
            self.list = look.list.clone();
            self.bullet_look = look.bullet.clone();
        }
        if !own.is_some_and(|s| s.own_margin) {
            self.margin = look.margin;
        }
        if !own.is_some_and(|s| s.own_indent) {
            self.indent = look.indent;
        }
        if !own.is_some_and(|s| s.own_line) {
            self.line_spacing = look.line_spacing;
        }
        if !own.is_some_and(|s| s.own_before) {
            self.space_before = look.space_before;
        }
        if !own.is_some_and(|s| s.own_after) {
            self.space_after = look.space_after;
        }
        for run in self.runs.iter_mut().chain(std::iter::once(&mut self.end)) {
            let source = run.source.clone();
            let own = source.as_deref();
            if !own.is_some_and(|s| s.own_size) {
                run.size = look.size;
            }
            if !own.is_some_and(|s| s.own_bold) {
                run.bold = look.bold;
            }
            if !own.is_some_and(|s| s.own_italic) {
                run.italic = look.italic;
            }
            if !own.is_some_and(|s| s.own_color) {
                run.color = look.color;
            }
        }
        self.end_size = self.end.size;
    }

    /// An empty paragraph at `level` that looks as that level does.
    pub fn new_at(level: u8, levels: &Levels) -> Self {
        let look = &levels[usize::from(level.min(8))];
        let end = Run {
            size: look.size,
            bold: look.bold,
            italic: look.italic,
            color: look.color,
            font: look.font.clone(),
            east_asian_font: look.east_asian_font.clone(),
            spacing: look.spacing,
            caps: look.caps,
            underline: look.underline,
            underline_kind: look.underline_kind,
            strike: look.strike,
            strike_double: look.strike_double,
            highlight: look.highlight,
            ..Run::default()
        };
        Paragraph {
            runs: Vec::new(),
            align: look.align,
            level: level.min(8),
            bullet: None,
            margin: look.margin,
            indent: look.indent,
            line_spacing: look.line_spacing,
            space_before: look.space_before,
            space_after: look.space_after,
            end_size: look.size,
            list: look.list.clone(),
            bullet_look: look.bullet.clone(),
            end,
            source: None,
        }
    }

    /// Size of the largest run, or of the paragraph end when it is empty.
    pub fn size(&self) -> f32 {
        self.runs
            .iter()
            .map(|run| run.size)
            .fold(None, |max: Option<f32>, size| {
                Some(max.map_or(size, |m| m.max(size)))
            })
            .unwrap_or(self.end_size)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    /// A line break inside the paragraph is `\n`.
    pub text: String,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    /// How it is underlined, when `underline` is on.
    pub underline_kind: UnderlineKind,
    pub strike: bool,
    /// Struck through twice (`dblStrike`), when `strike` is on.
    pub strike_double: bool,
    /// Space added after each character, points; negative to tighten.
    pub spacing: f32,
    /// The colour behind the text; `None` for none.
    pub highlight: Option<Rgba>,
    pub caps: Caps,
    /// `None` for the default, dark text.
    pub color: Option<Rgba>,
    /// Typefaces for Latin and for East Asian text, as the file names them.
    pub font: Option<String>,
    pub east_asian_font: Option<String>,
    /// Superscript (positive) or subscript (negative): how far the text is
    /// raised or lowered, in percent of its size; 0 for none.
    pub baseline: f32,
    /// What a click on the text does.
    pub link: Option<Link>,
    /// Where it was read from; `None` for text typed here in a paragraph
    /// made here.
    pub source: Option<Arc<RunSource>>,
}

impl Default for Run {
    fn default() -> Self {
        Self::new(String::new(), DEFAULT_TEXT_POINTS)
    }
}

impl Run {
    pub fn new(text: impl Into<String>, size: f32) -> Self {
        Self {
            text: text.into(),
            size,
            bold: false,
            italic: false,
            underline: false,
            underline_kind: UnderlineKind::default(),
            strike: false,
            strike_double: false,
            spacing: 0.0,
            highlight: None,
            caps: Caps::None,
            color: None,
            font: None,
            east_asian_font: None,
            baseline: 0.0,
            link: None,
            source: None,
        }
    }

    /// The same size, emphasis, colour and fonts.
    pub fn same_look(&self, other: &Run) -> bool {
        self.size == other.size
            && self.bold == other.bold
            && self.italic == other.italic
            && self.underline == other.underline
            && (!self.underline || self.underline_kind == other.underline_kind)
            && self.strike == other.strike
            && (!self.strike || self.strike_double == other.strike_double)
            && self.spacing == other.spacing
            && self.highlight == other.highlight
            && self.caps == other.caps
            && self.color == other.color
            && self.font == other.font
            && self.east_asian_font == other.east_asian_font
            && self.baseline == other.baseline
            && self.link == other.link
    }

    /// The same look and the same source: two such runs side by side can
    /// be one.
    pub fn joins(&self, other: &Run) -> bool {
        self.same_look(other)
            && match (&self.source, &other.source) {
                (None, None) => true,
                (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a.props == b.props && a.xml.is_empty(),
                _ => false,
            }
    }
}

pub mod guides;
pub mod place;
pub use guides::{Guide, GuideOrientation, GuideOrigin};

#[cfg(test)]
mod word_caret_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn text_shape(role: Role, lines: &[&str]) -> Shape {
        let mut shape = Shape::new(Frame::default(), Geometry::Rect, role);
        shape.text = Some(TextBody {
            paragraphs: lines
                .iter()
                .map(|line| Paragraph {
                    runs: vec![Run::new(*line, 18.0)],
                    ..Paragraph::default()
                })
                .collect(),
            ..TextBody::default()
        });
        shape
    }

    #[test]
    fn a_slide_is_named_by_its_title_or_first_text() {
        let mut slide = Slide::default();
        assert_eq!(slide.title(), None);
        let mut footer = text_shape(Role::Footer, &["机密"]);
        footer.inherited = true;
        slide.shapes.push(footer);
        assert_eq!(slide.title(), None);
        slide
            .shapes
            .push(text_shape(Role::Body, &["", "本文の最初の行"]));
        assert_eq!(slide.title().as_deref(), Some("本文の最初の行"));
        slide
            .shapes
            .push(text_shape(Role::Title, &["  第三季度报告  ", "副标题"]));
        assert_eq!(slide.title().as_deref(), Some("第三季度报告"));
        assert_eq!(
            slide.plain_text(),
            "机密\n\n本文の最初の行\n  第三季度报告  \n副标题"
        );
    }

    #[test]
    fn paragraph_size_is_its_largest_run() {
        let mut paragraph = Paragraph {
            end_size: 12.0,
            ..Paragraph::default()
        };
        assert_eq!(paragraph.size(), 12.0);
        paragraph.runs.push(Run::new("a", 20.0));
        paragraph.runs.push(Run::new("b", 32.0));
        assert_eq!(paragraph.size(), 32.0);
    }
}
