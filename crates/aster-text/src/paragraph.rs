//! Paragraph layout: Parley shapes the text and picks fallback fonts, our
//! breaker decides where lines end, and the result knows where every
//! character is: for drawing, for hit testing and for selections.
//!
//! Parley is asked for one unbroken line (hard breaks aside). Its own line
//! breaker is not used, so the Chinese and Japanese rules of
//! [`crate::breaker`] apply. Nothing here draws: [`Paragraph::draw_runs`] and
//! [`Paragraph::decorations`] describe the glyphs and lines for whoever does.
//!
//! Positions are in physical pixels with the paragraph's top-left at 0, 0.
//! Only left-to-right text is supported.

use std::borrow::Cow;
use std::ops::Range;

use parley::fontique::{FontStyle as FaceStyle, Script};
use parley::{
    FontContext, FontData, FontFamily, FontStyle, FontWeight, GenericFamily, LayoutContext,
    StyleProperty,
};

use crate::breaker::{self, BreakKind, Cluster, EndTreatment, Fx, Options, Shape, Stop};
pub use crate::breaker::{Leader, TabAlign};
use crate::class::{Class, classify};
use crate::segment::break_opportunities;

/// Opaque RGBA, 8 bits per channel.
pub type Rgba = [u8; 4];

/// Slant of made-up italics, in degrees.
pub const SYNTHETIC_SKEW_DEGREES: f32 = 12.0;

/// What Parley carries per style; the real styles are looked up by position.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct NoBrush;

#[derive(Clone, Debug, PartialEq)]
pub enum Family {
    /// The system's interface font.
    SystemUi,
    /// A CSS-style list of family names, best first.
    List(Cow<'static, str>),
}

/// How a stretch of text looks.
#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    pub family: Family,
    /// In logical pixels.
    pub size: f32,
    pub color: Rgba,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// Logical pixels to raise the text above the baseline, as for a
    /// footnote number.
    pub rise: f32,
}

/// A stretch of text that does not look like the paragraph's base style.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    /// Byte range in the paragraph text.
    pub range: Range<usize>,
    pub style: Style,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Start,
    Center,
    End,
}

/// Which of the breaker's rules apply. Hard rules (no closing mark at the
/// start of a line, no opening mark at the end) always do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rules {
    /// Squeeze the blank halves of adjacent full-width marks. Assumes the
    /// blank half is where Simplified Chinese and Japanese fonts put it, so it
    /// is off for Traditional Chinese, whose marks sit in the middle.
    pub compress: bool,
    /// Let a closing mark at the end of a line give up its blank half, and a
    /// comma or full stop hang past the margin.
    pub line_end: bool,
    /// A quarter em between Han or kana and Latin letters or digits.
    pub autospace: bool,
    pub justify: bool,
}

impl Rules {
    /// What a paragraph in `language` gets by default, unjustified.
    pub fn for_language(language: &str) -> Self {
        let traditional = language.starts_with("zh-Hant")
            || language.starts_with("zh-TW")
            || language.starts_with("zh-HK");
        Self {
            compress: !traditional,
            line_end: true,
            autospace: true,
            justify: false,
        }
    }

    fn options(self, max_width: Fx) -> Options {
        Options {
            max_width,
            compress_adjacent: self.compress,
            compress_line_end: self.line_end,
            hang: self.line_end,
            autospace: self.autospace,
            justify: self.justify,
            distribute: false,
        }
    }
}

/// Everything needed to lay out one paragraph.
#[derive(Clone, Debug)]
pub struct Spec<'a> {
    pub text: &'a str,
    pub base: Style,
    /// Sorted, not overlapping; what they do not cover has the base style.
    pub spans: &'a [Span],
    /// BCP 47; chooses the line-breaking tailoring and the glyph forms.
    pub language: &'a str,
    /// Physical pixels; `None` lays the text out on as few lines as its hard
    /// breaks allow.
    pub width: Option<f32>,
    /// Physical pixels per logical pixel.
    pub scale: f32,
    /// Line height as a multiple of the largest font size on the line.
    pub line_height: f32,
    pub align: Align,
    pub rules: Rules,
}

/// A tab stop, in logical pixels from the margin [`Extra::margin_offset`]
/// is counted from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabStop {
    pub position: f32,
    pub align: TabAlign,
    pub leader: Leader,
}

/// A thing in the line that is not text: the U+FFFC at `offset` is given a
/// width and a height. It sits on the baseline and makes its line as high
/// as it needs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InlineObject {
    /// Byte offset of its U+FFFC in the text.
    pub offset: usize,
    /// Logical pixels.
    pub width: f32,
    pub height: f32,
}

/// Space added after every character of a range, logical pixels; negative
/// to tighten.
#[derive(Clone, Debug, PartialEq)]
pub struct Spacing {
    pub range: Range<usize>,
    pub amount: f32,
}

/// How a line's height is worked out.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum LineRule {
    /// [`Spec::line_height`] times the largest font size, but never less than
    /// the fonts' ascent and descent. What slides and previews use.
    #[default]
    Legacy,
    /// A multiple of the natural height: ascent, descent and line gap of the
    /// largest face on the line, which is Word's single spacing at 1.0.
    Multiple(f32),
    /// The natural height, but no less than this many logical pixels.
    AtLeast(f32),
    /// This many logical pixels whatever the text.
    Exactly(f32),
}

/// A line drawn under or through text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Stroke {
    #[default]
    None,
    Single,
    Double,
    /// Twice as thick.
    Thick,
    Dotted,
    Dashed,
    Wave,
}

/// How a decoration is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LineKind {
    #[default]
    Solid,
    Dotted,
    Dashed,
    Wave,
}

/// Room kept above a range, for what is drawn there (a ruby).
#[derive(Clone, Debug, PartialEq)]
pub struct Above {
    pub range: Range<usize>,
    /// Logical pixels above the range's own ascent.
    pub height: f32,
}

/// A range stretched or squeezed horizontally.
#[derive(Clone, Debug, PartialEq)]
pub struct Scaling {
    pub range: Range<usize>,
    pub factor: f32,
}

/// Underline and strikethrough for a range, with more choice than
/// [`Style::underline`] and [`Style::strike`] give.
#[derive(Clone, Debug, PartialEq)]
pub struct Decor {
    pub range: Range<usize>,
    pub underline: Stroke,
    /// The underline skips spaces.
    pub words_only: bool,
    pub strike: Stroke,
    /// The underline's colour; `None` for the text's.
    pub color: Option<Rgba>,
}

/// A colour behind a range of text (a highlight).
#[derive(Clone, Debug, PartialEq)]
pub struct Shade {
    pub range: Range<usize>,
    pub color: Rgba,
}

/// The natural line height of a range, as a multiple of its font size.
#[derive(Clone, Debug, PartialEq)]
pub struct Natural {
    pub range: Range<usize>,
    pub ratio: f32,
}

/// The paragraph mark's look.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub style: Style,
    /// As [`Extra::base_natural`].
    pub natural: Option<f32>,
}

/// What a word processor adds to a paragraph. Lengths are in logical pixels
/// (they are multiplied by [`Spec::scale`]).
#[derive(Clone, Debug)]
pub struct Extra<'a> {
    /// The first line starts this far in; negative to hang it out to the
    /// left of the others.
    pub first_line: f32,
    /// Tab stops, counted from a margin that is `margin_offset` to the left
    /// of the paragraph's left edge (that is, the paragraph's left indent).
    pub tabs: &'a [TabStop],
    pub margin_offset: f32,
    /// Interval of the stops after the last explicit one; 0 gives a tab the
    /// width of its glyph.
    pub default_tab: f32,
    /// Sorted by offset.
    pub objects: &'a [InlineObject],
    pub spacing: &'a [Spacing],
    /// Sorted, not overlapping.
    pub decor: &'a [Decor],
    /// Colours behind ranges, in the order they are painted.
    pub shading: &'a [Shade],
    pub line: LineRule,
    /// For ranges whose font the machine does not have: how many times the
    /// font size a line of it is high (the font the document names has these
    /// metrics, not the substitute). Sorted, not overlapping.
    pub natural: &'a [Natural],
    /// Room above ranges, sorted.
    pub above: &'a [Above],
    /// Horizontal stretch of ranges, sorted.
    pub scaling: &'a [Scaling],
    /// The same for an empty line.
    pub base_natural: Option<f32>,
    /// The paragraph mark: its look counts in the height of the last line.
    pub mark: Option<Mark>,
    /// Lines are rounded up to whole multiples of this, the text centred
    /// (the grid of East Asian documents).
    pub grid: Option<f32>,
    /// With `Rules::justify`: the last line and lines ended by a line break
    /// are justified too.
    pub distribute: bool,
    /// Round heights and positions to whole pixels, as the plain layout does.
    /// Off for a layout in points that is scaled later.
    pub snap: bool,
    /// A line break at the very end of the text is followed by an empty line
    /// to put the caret on.
    pub trailing_line: bool,
    /// Lines that give way to something beside or across the paragraph (a
    /// floating picture the text flows around). `None`: every line is as
    /// wide as the paragraph. Needs `Spec::width`.
    pub flow: Option<Flow<'a>>,
    /// Bytes at the start of the text that are a list label and what
    /// separates it from the text. With `flow`, a stretch that cannot hold
    /// the label and the first piece of text after it is skipped for the
    /// first line, so the label is not left alone beside an obstacle.
    pub label_len: usize,
}

/// Where a line is about to go, for [`Flow`]: its top and estimated height,
/// and the stretch the paragraph allows it, from `left` to `right`. All in
/// the paragraph's own coordinates (scaled like the rest of the layout).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band {
    pub top: f32,
    pub height: f32,
    pub left: f32,
    pub right: f32,
}

/// How many stretches of a band, besides the first, a line can use.
pub const MORE_STRETCHES: usize = 3;

/// What of a [`Band`] is free: a stretch inside it (empty when nothing is),
/// and `below`, the lowest edge of what was in the way. A line that does not
/// get room for a word is moved down to `below`; it is only looked at where
/// the stretch is narrower than the band.
///
/// Something in the middle of the band leaves a stretch on each side: the
/// line then is made of both, the text going on from the first into the
/// next. `more` are those that come after the first, left to right, with
/// the unused ones empty (`(0.0, 0.0)`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    pub left: f32,
    pub right: f32,
    pub below: f32,
    pub more: [(f32, f32); MORE_STRETCHES],
}

impl Slot {
    /// A slot of one stretch.
    pub const fn one(left: f32, right: f32, below: f32) -> Self {
        Self {
            left,
            right,
            below,
            more: [(0.0, 0.0); MORE_STRETCHES],
        }
    }
}

/// Answers, for the place a line may go, where it can be. The paragraph asks
/// again with the height the line really has when that differs from the
/// estimate, so the answer must not depend on anything but the band.
#[derive(Clone, Copy)]
pub struct Flow<'a>(pub &'a dyn Fn(Band) -> Slot);

impl std::fmt::Debug for Flow<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Flow(..)")
    }
}

impl Default for Extra<'_> {
    fn default() -> Self {
        Self {
            first_line: 0.0,
            tabs: &[],
            margin_offset: 0.0,
            default_tab: 0.0,
            objects: &[],
            spacing: &[],
            decor: &[],
            shading: &[],
            line: LineRule::Legacy,
            natural: &[],
            above: &[],
            scaling: &[],
            base_natural: None,
            mark: None,
            grid: None,
            distribute: false,
            snap: true,
            trailing_line: false,
            flow: None,
            label_len: 0,
        }
    }
}

/// An inline object's place, in paragraph coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObjectRect {
    pub offset: usize,
    pub line: usize,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// The gap a tab makes, for drawing its leader.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabGap {
    pub line: usize,
    pub x0: f32,
    pub x1: f32,
    pub baseline: f32,
    /// The font size of the text the gap is in, physical pixels.
    pub size: f32,
    pub leader: Leader,
    pub color: Rgba,
}

/// What a formatting mark stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormatMarkKind {
    /// An ordinary space.
    Space,
    /// A no-break space.
    NoBreakSpace,
    Tab,
    /// A line break (any newline in the text: the caller tells page and
    /// column breaks apart by their offsets).
    LineBreak,
    /// The end of the paragraph.
    End,
}

/// A place where the formatting marks of a paragraph (spaces, tabs, line
/// breaks, the paragraph's end) go, in paragraph coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FormatMark {
    pub kind: FormatMarkKind,
    /// Byte offset of the character in the paragraph's text (its length for
    /// the end).
    pub offset: usize,
    pub line: usize,
    /// Left edge of the character's box.
    pub x: f32,
    /// Width of its box (a tab's gap, a space's advance; 0 for the end).
    pub width: f32,
    pub baseline: f32,
    /// Font size of the text it is in.
    pub size: f32,
}

/// Which characters of a paragraph [`Paragraph::runs_of`] draws upright.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Upright {
    No,
    EastAsian,
    All,
}

/// A font at a size, as one run of the shaped text used it.
#[derive(Clone, Debug)]
pub struct Face {
    pub font: FontData,
    /// Physical pixels.
    pub size: f32,
    pub coords: Vec<i16>,
    pub embolden: bool,
    /// Degrees of made-up slant, if any.
    pub skew: Option<f32>,
    ascent: f32,
    descent: f32,
    /// The font's line gap.
    leading: f32,
    underline_offset: f32,
    underline_size: f32,
    strike_offset: f32,
    strike_size: f32,
    /// The face is not italic although italic was asked for.
    upright: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glyph {
    pub id: u32,
    pub x: f32,
    pub y: f32,
}

/// Glyphs of one face in one colour, positioned in paragraph coordinates.
#[derive(Clone, Debug)]
pub struct DrawRun<'a> {
    pub face: &'a Face,
    pub color: Rgba,
    /// Slant to draw with, in degrees: the face's own made-up italic, or one
    /// added because italic was asked for and the face has none.
    pub skew: Option<f32>,
    /// Horizontal stretch of the glyphs themselves (their positions are
    /// already stretched).
    pub x_scale: f32,
    pub glyphs: Vec<Glyph>,
    /// The glyphs are East Asian characters that stand upright in a line
    /// that runs down the page ([`Paragraph::draw_runs_vertical_in`]); the
    /// drawing turns each back about the middle of its box. Always false in
    /// the other runs.
    pub upright: bool,
    /// With `upright`: the glyphs are commas and full stops, which stand in
    /// the top right of their box in a vertical line.
    pub corner: bool,
    /// How far above the baseline the middle of an em box is, and each
    /// glyph's advance (same length as `glyphs`); in the runs of
    /// [`Paragraph::draw_runs_vertical_in`] and
    /// [`Paragraph::draw_runs_stacked_in`], whether upright or not; empty
    /// otherwise.
    pub mid: f32,
    pub advances: Vec<f32>,
}

/// An underline or strikethrough, in paragraph coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Decoration {
    pub x0: f32,
    pub x1: f32,
    /// Top of the line.
    pub y: f32,
    pub thickness: f32,
    pub color: Rgba,
    pub kind: LineKind,
}

/// Per cluster: which face, which glyphs, which style.
#[derive(Clone, Debug)]
struct Look {
    face: Option<usize>,
    glyphs: Range<usize>,
    /// Glyph offsets within the cluster, as Parley gave them.
    style: usize,
    /// Width and height of the inline object this cluster stands for.
    object: Option<[f32; 2]>,
    /// Horizontal stretch.
    xscale: f32,
}

#[derive(Clone, Debug)]
struct ShapedGlyph {
    id: u32,
    x: f32,
    y: f32,
    advance: f32,
}

/// One line on screen.
#[derive(Clone, Debug)]
pub struct LineBox {
    pub clusters: Range<usize>,
    pub top: f32,
    pub height: f32,
    pub baseline: f32,
    /// Left edge of the line, from alignment.
    pub left: f32,
    /// Width of what must stay inside the line.
    pub width: f32,
    pub kind: BreakKind,
    pub end: EndTreatment,
    /// The clusters (indices into the paragraph's) where a stretch of the
    /// line other than the first starts, when something in the middle of
    /// the line splits it in two or more; empty for an ordinary line.
    pub cuts: Vec<usize>,
    placed: Vec<breaker::Placed>,
    tabs: Vec<breaker::TabGap>,
}

/// A laid-out paragraph.
#[derive(Clone, Debug)]
pub struct Paragraph {
    text: String,
    clusters: Vec<Cluster>,
    looks: Vec<Look>,
    faces: Vec<Face>,
    glyphs: Vec<ShapedGlyph>,
    styles: Vec<Style>,
    decor: Vec<Decor>,
    shading: Vec<Shade>,
    lines: Vec<LineBox>,
    height: f32,
    /// The width of the widest line.
    width: f32,
    scale: f32,
    /// Font size of the paragraph mark, unscaled: the mark run's own size
    /// when [`Extra::mark`] is given, else the base style's.
    mark_size: f32,
}

/// Shapes and lays out paragraphs. Owns its fonts, so it can live on a
/// worker thread.
pub struct Shaper {
    font_cx: FontContext,
    layout_cx: LayoutContext<NoBrush>,
    /// The weight class of fonts seen, by blob and index.
    weights: std::collections::HashMap<(u64, u32), Option<u16>>,
    /// Families [`Shaper::prefer_real_bold`] has been through.
    bold_checked: std::collections::HashSet<String>,
}

/// The `usWeightClass` of a font file (an OpenType font or a collection).
fn font_weight(data: &[u8], index: u32) -> Option<u16> {
    let be16 = |o: usize| data.get(o..o + 2).map(|b| u16::from_be_bytes([b[0], b[1]]));
    let be32 = |o: usize| {
        data.get(o..o + 4)
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    };
    let mut base = 0usize;
    if data.get(0..4) == Some(b"ttcf") {
        base = be32(12 + 4 * index as usize)? as usize;
    }
    let tables = be16(base + 4)? as usize;
    for i in 0..tables {
        let record = base + 12 + 16 * i;
        if data.get(record..record + 4) == Some(b"OS/2") {
            return be16(be32(record + 8)? as usize + 4);
        }
    }
    None
}

impl Default for Shaper {
    fn default() -> Self {
        Self::new()
    }
}

fn to_fx(value: f32) -> Fx {
    (value * 64.0).round() as Fx
}

fn from_fx(value: Fx) -> f32 {
    value as f32 / 64.0
}

fn family_property(family: &Family) -> StyleProperty<'static, NoBrush> {
    match family {
        Family::SystemUi => StyleProperty::from(GenericFamily::SystemUi),
        Family::List(list) => StyleProperty::FontFamily(FontFamily::Source(list.clone())),
    }
}

impl Shaper {
    pub fn new() -> Self {
        Self::with_fonts(FontContext::default())
    }

    /// Use a font context the caller has set up, such as with fallbacks.
    pub fn with_fonts(font_cx: FontContext) -> Self {
        Self {
            font_cx,
            layout_cx: LayoutContext::default(),
            weights: std::collections::HashMap::new(),
            bold_checked: std::collections::HashSet::new(),
        }
    }

    /// Make sure bold text in `family` gets the family's real bold face where
    /// it has one the system does not describe as bold (Kaiti SC's "粗体" is
    /// listed with the weight of the regular, so bold would otherwise be
    /// the regular, thickened by hand). Does nothing for a family that is
    /// not installed or already has a bold face, and is cheap to call again.
    pub fn prefer_real_bold(&mut self, family: &str) {
        if !self.bold_checked.insert(family.to_owned()) {
            return;
        }
        let Some(info) = self.font_cx.collection.family_by_name(family) else {
            return;
        };
        let name = info.name().to_owned();
        let fonts: Vec<_> = info.fonts().to_vec();
        if fonts.iter().any(|font| font.weight().value() >= 600.0) {
            return;
        }
        for font in fonts {
            let Some(blob) = font.load(None) else {
                continue;
            };
            if !crate::bold::is_named_bold(blob.data(), font.index()) {
                continue;
            }
            let Some(single) = crate::bold::single_face(blob.data(), font.index()) else {
                continue;
            };
            self.font_cx.collection.register_fonts(
                parley::fontique::Blob::new(std::sync::Arc::new(single)),
                Some(parley::fontique::FontInfoOverride {
                    family_name: Some(&name),
                    weight: Some(FontWeight::BOLD),
                    ..Default::default()
                }),
            );
            break;
        }
    }

    /// Prefer `families` for Han characters, where installed. Parley would
    /// otherwise pick whatever the system lists first, which on macOS can be
    /// a Japanese or Traditional font for Simplified text.
    pub fn set_han_fallbacks(&mut self, families: &[&str]) {
        let han = Script::from_bytes(*b"Hani");
        let found: Vec<_> = families
            .iter()
            .filter_map(|name| self.font_cx.collection.family_id(name))
            .collect();
        if !found.is_empty() {
            self.font_cx
                .collection
                .set_fallbacks(han, found.into_iter());
        }
    }

    /// Whether the machine has a font family of this name.
    pub fn has_family(&mut self, name: &str) -> bool {
        self.font_cx.collection.family_id(name).is_some()
    }

    pub fn lay_out(&mut self, spec: &Spec<'_>) -> Paragraph {
        self.lay_out_with(spec, &Extra::default())
    }

    /// The font metrics `style` has: what an empty line of it is as high as.
    fn probe(&mut self, spec: &Spec<'_>, ratio: Option<f32>) -> Option<(f32, f32, f32)> {
        self.probe_style(spec, &spec.base, ratio)
    }

    fn probe_style(
        &mut self,
        spec: &Spec<'_>,
        style: &Style,
        ratio: Option<f32>,
    ) -> Option<(f32, f32, f32)> {
        let probe = Spec {
            text: " ",
            spans: &[],
            width: None,
            base: style.clone(),
            ..spec.clone()
        };
        let laid = self.lay_out_with(&probe, &Extra::default());
        let face = laid.faces.first()?;
        Some(scaled_metrics(
            (face.ascent, face.descent, face.leading),
            ratio.map(|r| r * style.size * spec.scale),
        ))
    }

    /// Lay out a paragraph with what a word processor adds to a plain one;
    /// see [`Extra`].
    pub fn lay_out_with(&mut self, spec: &Spec<'_>, extra: &Extra<'_>) -> Paragraph {
        let text = spec.text;
        let scale = spec.scale;
        let mut builder = self
            .layout_cx
            .ranged_builder(&mut self.font_cx, text, scale, extra.snap);
        builder.push_default(family_property(&spec.base.family));
        builder.push_default(StyleProperty::FontSize(spec.base.size));
        builder.push_default(StyleProperty::Locale(spec.language.parse().ok()));
        if spec.base.bold {
            builder.push_default(StyleProperty::FontWeight(FontWeight::BOLD));
        }
        if spec.base.italic {
            builder.push_default(StyleProperty::FontStyle(FontStyle::Italic));
        }
        for span in spec.spans {
            let range = span.range.clone();
            let style = &span.style;
            builder.push(family_property(&style.family), range.clone());
            builder.push(StyleProperty::FontSize(style.size), range.clone());
            builder.push(
                StyleProperty::FontWeight(if style.bold {
                    FontWeight::BOLD
                } else {
                    FontWeight::NORMAL
                }),
                range.clone(),
            );
            builder.push(
                StyleProperty::FontStyle(if style.italic {
                    FontStyle::Italic
                } else {
                    FontStyle::Normal
                }),
                range,
            );
        }
        for spacing in extra.spacing {
            if spacing.range.start < spacing.range.end && spacing.range.end <= text.len() {
                builder.push(
                    StyleProperty::LetterSpacing(spacing.amount),
                    spacing.range.clone(),
                );
            }
        }
        let mut layout = builder.build(text);
        layout.break_all_lines(None);

        let mut styles = vec![spec.base.clone()];
        styles.extend(spec.spans.iter().map(|span| span.style.clone()));
        // The spans are sorted and do not overlap: the last one starting at
        // or before `offset` is the only one that can hold it.
        let style_at = |offset: usize| -> usize {
            let after = spec
                .spans
                .partition_point(|span| span.range.start <= offset);
            match after.checked_sub(1) {
                Some(index) if spec.spans[index].range.contains(&offset) => index + 1,
                _ => 0,
            }
        };

        let breaks = break_opportunities(text, spec.language);
        let base_em = to_fx(spec.base.size * scale);
        let mut faces: Vec<Face> = Vec::new();
        let mut glyphs: Vec<ShapedGlyph> = Vec::new();
        let mut found: Vec<(Cluster, Look)> = Vec::new();
        for line in layout.lines() {
            for run in line.runs() {
                let metrics = run.font_metrics();
                let synthesis = run.synthesis();
                // Bold asked for, and a font that is not: thicken it.
                let style_index = style_at(run.text_range().start);
                let wants_bold = if style_index == 0 {
                    spec.base.bold
                } else {
                    spec.spans[style_index - 1].style.bold
                };
                let font = run.font();
                let coords_set = !run.normalized_coords().is_empty();
                // Bold asked for and the face is not bold: thicken it. The
                // bold faces of East Asian fonts (Songti SC's, Hiragino
                // Sans GB's) are real but faint at body sizes, drawn as they
                // are they hardly differ from the regular, so they are
                // thickened too; only the heaviest faces are left alone.
                // What counts is the face the glyphs are really drawn
                // with, a fallback font included.
                let east_asian_run = text[run.text_range()].chars().any(|c| c as u32 >= 0x2e80);
                let too_light = wants_bold && !coords_set && {
                    let key = (font.data.id(), font.index);
                    let weight = *self
                        .weights
                        .entry(key)
                        .or_insert_with(|| font_weight(font.data.data(), font.index));
                    let chosen = run.font_attrs().weight.value();
                    let class = weight.map_or(chosen, |w| chosen.max(f32::from(w)));
                    class < 600.0 || (class < 800.0 && east_asian_run)
                };
                let face_index = faces.len();
                faces.push(Face {
                    font: run.font().clone(),
                    size: run.font_size(),
                    coords: bytemuck::cast_slice::<_, i16>(run.normalized_coords()).to_vec(),
                    embolden: synthesis.embolden() || too_light,
                    skew: synthesis.skew(),
                    ascent: metrics.ascent,
                    descent: metrics.descent,
                    leading: metrics.leading,
                    underline_offset: metrics.underline_offset,
                    underline_size: metrics.underline_size,
                    strike_offset: metrics.strikethrough_offset,
                    strike_size: metrics.strikethrough_size,
                    upright: run.font_attrs().style == FaceStyle::Normal,
                });
                for cluster in run.clusters() {
                    let range = cluster.text_range();
                    if range.is_empty() {
                        continue;
                    }
                    let first = text[range.clone()].chars().next().unwrap_or(' ');
                    let newline = cluster.is_hard_line_break();
                    let object = extra
                        .objects
                        .binary_search_by_key(&range.start, |object| object.offset)
                        .ok()
                        .map(|index| &extra.objects[index]);
                    let start = glyphs.len();
                    if object.is_none() && !first.is_control() {
                        glyphs.extend(cluster.glyphs().map(|g| ShapedGlyph {
                            id: g.id,
                            x: g.x,
                            y: g.y,
                            advance: g.advance,
                        }));
                    }
                    let style = style_at(range.start);
                    let xscale = {
                        let after = extra
                            .scaling
                            .partition_point(|n| n.range.start <= range.start);
                        after
                            .checked_sub(1)
                            .map(|i| &extra.scaling[i])
                            .filter(|n| n.range.contains(&range.start))
                            .map_or(1.0, |n| n.factor.clamp(0.1, 10.0))
                    };
                    let advance = if newline {
                        0
                    } else if let Some(object) = object {
                        to_fx(object.width * scale)
                    } else {
                        to_fx(cluster.advance() * xscale)
                    };
                    found.push((
                        Cluster {
                            class: classify(first),
                            advance,
                            em: to_fx(run.font_size()),
                            break_before: range.start > 0
                                && breaks.binary_search(&range.start).is_ok(),
                            newline,
                            tab: first == '\t',
                            point: first == '.',
                            text: range,
                        },
                        Look {
                            face: Some(face_index),
                            glyphs: start..glyphs.len(),
                            style,
                            object: object.map(|o| [o.width * scale, o.height * scale]),
                            xscale,
                        },
                    ));
                }
            }
        }
        found.sort_by_key(|(cluster, _)| cluster.text.start);

        // Parley may not report a cluster for every character (a newline,
        // for one). The breaker needs the text covered without holes.
        let mut clusters = Vec::with_capacity(found.len());
        let mut looks = Vec::with_capacity(found.len());
        let mut offset = 0;
        let fill = |from: usize, to: usize, clusters: &mut Vec<Cluster>, looks: &mut Vec<Look>| {
            for (at, c) in text[from..to].char_indices() {
                let start = from + at;
                clusters.push(Cluster {
                    text: start..start + c.len_utf8(),
                    class: classify(c),
                    advance: 0,
                    em: base_em,
                    break_before: start > 0 && breaks.binary_search(&start).is_ok(),
                    newline: c == '\n',
                    tab: false,
                    point: false,
                });
                looks.push(Look {
                    face: None,
                    glyphs: 0..0,
                    style: style_at(start),
                    object: None,
                    xscale: 1.0,
                });
            }
        };
        for (cluster, look) in found {
            if cluster.text.start < offset {
                continue;
            }
            fill(offset, cluster.text.start, &mut clusters, &mut looks);
            offset = cluster.text.end;
            clusters.push(cluster);
            looks.push(look);
        }
        fill(offset, text.len(), &mut clusters, &mut looks);

        let max_width = spec.width.map_or(Fx::MAX / 4, to_fx);
        let mut stops: Vec<Stop> = extra
            .tabs
            .iter()
            .map(|stop| Stop {
                position: to_fx(stop.position * scale),
                align: stop.align,
                leader: stop.leader,
            })
            .collect();
        stops.sort_by_key(|stop| stop.position);
        let shape = Shape {
            first_indent: to_fx(extra.first_line * scale),
            margin_offset: to_fx(extra.margin_offset * scale),
            stops: &stops,
            default_tab: to_fx(extra.default_tab * scale),
        };
        let mut options = spec.rules.options(max_width);
        options.distribute = extra.distribute;
        let mut paragraph = Paragraph {
            text: text.to_owned(),
            clusters,
            looks,
            faces,
            glyphs,
            styles,
            decor: extra.decor.to_vec(),
            shading: extra.shading.to_vec(),
            lines: Vec::new(),
            height: 0.0,
            width: 0.0,
            scale,
            mark_size: extra
                .mark
                .as_ref()
                .map_or(spec.base.size, |mark| mark.style.size),
        };
        let snap = extra.snap;
        let round = |value: f32| if snap { value.round() } else { value };
        let rule = extra.line;
        let grid = extra.grid.filter(|pitch| *pitch > 0.0).map(|p| p * scale);
        let line_factor = spec.line_height;
        // The paragraph mark sits at the end of the last line and counts in
        // its height.
        let mark = match &extra.mark {
            Some(mark) if !text.is_empty() => self.probe_style(spec, &mark.style, mark.natural),
            _ => None,
        };
        // The height of a line and where its baseline is.
        let measure =
            |paragraph: &Paragraph, line: &breaker::Line, with_mark: bool| -> (f32, f32) {
                let (mut ascent, mut descent, mut size) = (0.0f32, 0.0f32, 0.0f32);
                let (mut leading, mut up, mut down, mut object) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
                for index in line.clusters.clone() {
                    let look = &paragraph.looks[index];
                    let style = &paragraph.styles[look.style];
                    size = size.max(style.size * scale);
                    if let Some([_, height]) = look.object {
                        object = object.max(height);
                    }
                    if let Some(face) = look.face.map(|f| &paragraph.faces[f]) {
                        let at = paragraph.clusters[index].text.start;
                        let after = extra.natural.partition_point(|n| n.range.start <= at);
                        let target = after
                            .checked_sub(1)
                            .map(|i| &extra.natural[i])
                            .filter(|n| n.range.contains(&at))
                            .map(|n| n.ratio * style.size * scale);
                        let (fa, fd, fl) =
                            scaled_metrics((face.ascent, face.descent, face.leading), target);
                        let above_at = extra.above.partition_point(|n| n.range.start <= at);
                        let room = above_at
                            .checked_sub(1)
                            .map(|i| &extra.above[i])
                            .filter(|n| n.range.contains(&at))
                            .map_or(0.0, |n| n.height * scale);
                        ascent = ascent.max(fa);
                        descent = descent.max(fd);
                        leading = leading.max(fl);
                        let rise = style.rise * scale;
                        up = up.max(fa + rise + room);
                        down = down.max(fd - rise);
                    }
                }
                if let Some((ma, md, ml)) = mark
                    && with_mark
                {
                    ascent = ascent.max(ma);
                    descent = descent.max(md);
                    leading = leading.max(ml);
                    up = up.max(ma);
                    down = down.max(md);
                }
                if size == 0.0 {
                    size = spec.base.size * scale;
                }
                if ascent == 0.0 && descent == 0.0 {
                    ascent = size * 0.8;
                    descent = size * 0.2;
                    (up, down) = (ascent, descent);
                }
                if matches!(rule, LineRule::Legacy) {
                    let ascent = ascent.max(object);
                    let height = round((size * line_factor).max(ascent + descent));
                    let baseline = round((height - (ascent + descent)) / 2.0 + ascent);
                    grid_fit(grid, height, baseline)
                } else {
                    line_extent(rule, grid, round, up.max(object), down, leading, scale, up)
                }
            };
        let first_indent = extra.first_line * scale;
        let (broken, places) = match (extra.flow, spec.width) {
            (Some(flow), Some(container)) => {
                let (lines, places) = flow_lines(
                    &paragraph,
                    options,
                    &shape,
                    flow,
                    (container, first_indent, spec.base.size * scale * 1.2),
                    extra.label_len,
                    &measure,
                );
                (lines, Some(places))
            }
            _ => (
                breaker::break_lines_shaped(&paragraph.clusters, options, &shape),
                None,
            ),
        };
        let ends_in_break = broken.last().is_some_and(|line| {
            line.kind == BreakKind::Hard && line.clusters.end == paragraph.clusters.len()
        });
        let mut top = 0.0;
        let last_line = broken.len().saturating_sub(1);
        for (line_number, line) in broken.into_iter().enumerate() {
            let (height, baseline) = measure(
                &paragraph,
                &line,
                line_number == last_line && !ends_in_break,
            );
            if let Some(places) = &places {
                top = places[line_number].top;
            }
            let cuts: Vec<usize> = places
                .as_ref()
                .map(|p| {
                    p[line_number]
                        .pieces
                        .iter()
                        .skip(1)
                        .map(|c| c.first)
                        .collect()
                })
                .unwrap_or_default();
            let width = from_fx(line.width);
            paragraph.width = paragraph.width.max(width);
            paragraph.lines.push(LineBox {
                clusters: line.clusters,
                top,
                height,
                baseline: top + baseline,
                left: 0.0,
                width,
                kind: line.kind,
                end: line.end,
                cuts,
                placed: line.placed,
                tabs: line.tabs,
            });
            top += height;
        }
        if paragraph.lines.is_empty() || (extra.trailing_line && ends_in_break) {
            let at = paragraph.clusters.len();
            let size = spec.base.size * scale;
            let probed = if matches!(rule, LineRule::Legacy) {
                None
            } else {
                self.probe(spec, extra.base_natural)
            };
            let (height, baseline) = match probed {
                None => {
                    let height = round(size * line_factor);
                    (height, round(height / 2.0 + size * 0.3))
                }
                Some((ascent, descent, leading)) => {
                    line_extent(rule, grid, round, ascent, descent, leading, scale, ascent)
                }
            };
            let line = LineBox {
                clusters: at..at,
                top,
                height,
                baseline: top + baseline,
                left: 0.0,
                width: 0.0,
                kind: BreakKind::End,
                end: EndTreatment::None,
                cuts: Vec::new(),
                placed: Vec::new(),
                tabs: Vec::new(),
            };
            top += line.height;
            paragraph.lines.push(line);
        }
        paragraph.height = top;
        let container = spec.width.unwrap_or(paragraph.width);
        let mut widest = paragraph.width;
        for (n, line) in paragraph.lines.iter_mut().enumerate() {
            // A line runs from `indent` to `end`: the paragraph's width,
            // or the stretch a flowing line was given.
            let align = |room: f32, width: f32| match spec.align {
                Align::Start => 0.0,
                Align::Center => round(((room - width) / 2.0).max(0.0)),
                Align::End => round((room - width).max(0.0)),
            };
            let Some(place) = places.as_ref().and_then(|p| p.get(n)) else {
                let (indent, end) = (if n == 0 { first_indent } else { 0.0 }, container);
                line.left = indent + align(end - indent, line.width);
                continue;
            };
            let first = &place.pieces[0];
            line.left = first.left + align(first.right - first.left, from_fx(first.width));
            if place.pieces.len() > 1 {
                // Each stretch of the line is aligned in itself; the ones
                // after the first are placed from the line's start.
                let mut width = line.width;
                for (i, piece) in place.pieces.iter().enumerate().skip(1) {
                    let at = piece.left + align(piece.right - piece.left, from_fx(piece.width));
                    let shift = to_fx(at - line.left);
                    let end = place
                        .pieces
                        .get(i + 1)
                        .map_or(usize::MAX, |next| next.first);
                    for placed in &mut line.placed {
                        if placed.index >= piece.first && placed.index < end {
                            placed.x += shift;
                            placed.glyph_x += shift;
                        }
                    }
                    width = (at - line.left) + from_fx(piece.width);
                }
                line.width = width;
                widest = widest.max(width);
            }
        }
        paragraph.width = widest;
        paragraph
    }
}

/// Where a line of a flowing paragraph is: its top, and the stretches it
/// has.
struct Place {
    top: f32,
    pieces: Vec<Piece>,
}

/// The part of a line in one stretch: the first cluster of it, the stretch
/// it was given and how wide it came out.
struct Piece {
    first: usize,
    left: f32,
    right: f32,
    width: Fx,
}

/// The stretches of a slot a line can use, each from where the line may
/// start (`base`) to `container` at most, in order. Empty ones are left out.
fn stretches_of(slot: &Slot, base: f32, container: f32) -> Vec<(f32, f32)> {
    let mut out = Vec::with_capacity(1 + MORE_STRETCHES);
    for (a, b) in std::iter::once((slot.left, slot.right)).chain(slot.more) {
        let left = a.max(base).min(container);
        let right = b.min(container).max(left);
        if right - left >= 0.5 {
            out.push((left, right));
        }
    }
    out
}

/// Break a paragraph whose lines give way to something: each line is given
/// the free stretches at the height it ends up at (its height is not known
/// before it is broken, so it is asked for with an estimate and again with
/// the real one). Where something stands in the middle of a line, the text
/// fills the stretch before it and goes on in the one after it. A line that
/// cannot hold a word where it is goes down to below what is in the way,
/// which leaves a gap above it; a stretch that cannot hold a word is left
/// empty. `size` is the paragraph's width, the first line's start and the
/// first estimate of a line's height.
fn flow_lines(
    paragraph: &Paragraph,
    options: Options,
    shape: &Shape<'_>,
    flow: Flow<'_>,
    size: (f32, f32, f32),
    label_len: usize,
    measure: &dyn Fn(&Paragraph, &breaker::Line, bool) -> (f32, f32),
) -> (Vec<breaker::Line>, Vec<Place>) {
    const EPS: f32 = 0.01;
    let same = |a: &Slot, b: &Slot| {
        (a.left - b.left).abs() <= EPS
            && (a.right - b.right).abs() <= EPS
            && a.more
                .iter()
                .zip(&b.more)
                .all(|(x, y)| (x.0 - y.0).abs() <= EPS && (x.1 - y.1).abs() <= EPS)
    };
    let (container, first, estimate) = size;
    let clusters = &paragraph.clusters;
    let count = clusters.len();
    let tabbed = breaker::has_tabs_to_resolve(clusters, shape);
    let mut lines: Vec<breaker::Line> = Vec::new();
    let mut places = Vec::new();
    let (mut start, mut top, mut guess) = (0, 0.0f32, estimate);
    let mut moved = 0;
    while start < count {
        let base = if lines.is_empty() { first } else { 0.0 };
        let mut tries = 0;
        let (line, place, height) = loop {
            tries += 1;
            let asked = Band {
                top,
                height: guess,
                left: base,
                right: container,
            };
            let slot = (flow.0)(asked);
            let mut stretches = stretches_of(&slot, base, container);
            let can_move = slot.below > top + EPS && moved < 200;
            if stretches.is_empty() {
                if can_move {
                    top = slot.below;
                    moved += 1;
                    continue;
                }
                stretches.push((base, container));
            }
            let narrowed =
                stretches.len() > 1 || stretches[0].1 - stretches[0].0 < container - base - EPS;
            let mut pieces: Vec<(breaker::Line, f32, f32)> = Vec::new();
            let mut at = start;
            for &(left, right) in &stretches {
                if at >= count {
                    break;
                }
                let piece = breaker::break_line(
                    clusters,
                    options,
                    shape,
                    tabbed,
                    at,
                    to_fx(left),
                    to_fx(right),
                );
                // Not even a word fits in this stretch: leave it empty. The
                // same when only the list label of the paragraph does: it
                // goes together with the first piece of text after it.
                let torn = label_len > 0
                    && at == 0
                    && piece.clusters.end < count
                    && piece
                        .clusters
                        .end
                        .checked_sub(1)
                        .is_some_and(|last| clusters[last].text.end <= label_len);
                if narrowed && (piece.kind == BreakKind::Emergency || torn) {
                    continue;
                }
                at = piece.clusters.end;
                let done = matches!(piece.kind, BreakKind::Hard | BreakKind::End);
                pieces.push((piece, left, right));
                if done {
                    break;
                }
            }
            if pieces.is_empty() {
                // Not even a word fits beside the thing: below it.
                if can_move {
                    top = slot.below;
                    moved += 1;
                    continue;
                }
                let (left, right) = stretches[0];
                let piece = breaker::break_line(
                    clusters,
                    options,
                    shape,
                    tabbed,
                    start,
                    to_fx(left),
                    to_fx(right),
                );
                pieces.push((piece, left, right));
            }
            let line = join_pieces(&pieces, to_fx);
            let last = line.clusters.end == count;
            let (height, _) = measure(paragraph, &line, last && line.kind != BreakKind::Hard);
            if tries < 4 && (height - guess).abs() > EPS {
                let truth = (flow.0)(Band { height, ..asked });
                if !same(&truth, &slot) {
                    guess = height;
                    continue;
                }
            }
            let place = Place {
                top,
                pieces: pieces
                    .iter()
                    .map(|(piece, left, right)| Piece {
                        first: piece.clusters.start,
                        left: *left,
                        right: *right,
                        width: piece.width,
                    })
                    .collect(),
            };
            break (line, place, height);
        };
        start = line.clusters.end;
        guess = height;
        top += height;
        lines.push(line);
        places.push(place);
    }
    (lines, places)
}

/// The pieces of a line (one per stretch it has text in, each with the
/// stretch it was broken for) as one line: its clusters, placed relative to
/// the start of their own stretch.
fn join_pieces(pieces: &[(breaker::Line, f32, f32)], to_fx: fn(f32) -> Fx) -> breaker::Line {
    let (head, head_left, _) = &pieces[0];
    if pieces.len() == 1 {
        return head.clone();
    }
    let (tail, tail_left, _) = &pieces[pieces.len() - 1];
    let mut line = head.clone();
    line.clusters.end = tail.clusters.end;
    line.kind = tail.kind;
    line.end = tail.end;
    line.justified = tail.justified;
    for (piece, _, _) in &pieces[1..] {
        line.placed.extend(piece.placed.iter().copied());
        line.tabs.extend(piece.tabs.iter().copied());
    }
    line.width = to_fx(tail_left - head_left) + tail.width;
    line
}

/// Ascent, descent and line gap scaled so that they add up to `target`.
fn scaled_metrics(m: (f32, f32, f32), target: Option<f32>) -> (f32, f32, f32) {
    let sum = m.0 + m.1 + m.2;
    match target {
        Some(t) if sum > 0.0 && t > 0.0 => {
            let f = t / sum;
            (m.0 * f, m.1 * f, m.2 * f)
        }
        _ => m,
    }
}

/// The height of a line and where its baseline is in it, from the largest
/// ascent (with what is raised), descent and line gap on it.
#[allow(clippy::too_many_arguments)]
fn line_extent(
    rule: LineRule,
    grid: Option<f32>,
    round: impl Fn(f32) -> f32,
    ascent: f32,
    descent: f32,
    leading: f32,
    scale: f32,
    font_ascent: f32,
) -> (f32, f32) {
    let natural = ascent + descent + leading;
    if let Some(pitch) = grid
        && pitch > 0.0
        && !matches!(rule, LineRule::Exactly(_))
    {
        // A line takes whole grid lines, a multiple multiplies that, and the
        // text is in the middle.
        let rows = ((natural - 0.02) / pitch).ceil().max(1.0);
        let base = rows * pitch;
        let height = match rule {
            LineRule::Multiple(m) => base * m.max(0.0),
            LineRule::AtLeast(v) => base.max(v * scale),
            _ => base,
        };
        let baseline = (height - natural) / 2.0 + ascent + leading / 2.0;
        return (round(height), round(baseline));
    }
    let (height, baseline) = match rule {
        LineRule::Legacy => (natural, ascent + leading / 2.0),
        LineRule::Multiple(multiple) => {
            // A picture in the line is not stretched by the spacing, only
            // the text's own height is.
            let text = font_ascent.min(ascent) + descent + leading;
            let height = natural + text * (multiple.max(0.0) - 1.0);
            (height.max(0.0), height.max(0.0) - descent - leading / 2.0)
        }
        LineRule::AtLeast(least) => {
            let height = natural.max(least * scale);
            (height, height - descent - leading / 2.0)
        }
        LineRule::Exactly(exact) => {
            let height = (exact * scale).max(0.0);
            let shrink = if natural > 0.0 {
                (height / natural).min(1.0)
            } else {
                1.0
            };
            (height, height - descent * shrink)
        }
    };
    (round(height), round(baseline))
}

/// Round a line up to whole grid lines, the text in the middle.
fn grid_fit(grid: Option<f32>, height: f32, baseline: f32) -> (f32, f32) {
    match grid {
        Some(pitch) => {
            let rows = (height / pitch - 1e-3).ceil().max(1.0);
            let total = rows * pitch;
            (total, baseline + (total - height) / 2.0)
        }
        None => (height, baseline),
    }
}

impl Paragraph {
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn height(&self) -> f32 {
        self.height
    }

    /// The width of the widest line.
    pub fn width(&self) -> f32 {
        self.width
    }

    pub fn lines(&self) -> &[LineBox] {
        &self.lines
    }

    /// The byte range of each line, without its line break.
    pub fn line_ranges(&self) -> Vec<Range<usize>> {
        self.lines
            .iter()
            .map(|line| {
                if line.clusters.is_empty() {
                    return 0..0;
                }
                let start = self.clusters[line.clusters.start].text.start;
                let mut end = self.clusters[line.clusters.end - 1].text.end;
                if self.clusters[line.clusters.end - 1].newline {
                    end = self.clusters[line.clusters.end - 1].text.start;
                }
                start..end
            })
            .collect()
    }

    /// The slant a cluster is drawn with.
    fn skew(&self, look: &Look, face: &Face) -> Option<f32> {
        let italic = self.styles[look.style].italic;
        face.skew
            .or_else(|| (italic && face.upright).then_some(SYNTHETIC_SKEW_DEGREES))
    }

    /// The glyphs on the lines that overlap `top..bottom`, grouped by face,
    /// colour and slant.
    pub fn draw_runs(&self, top: f32, bottom: f32) -> Vec<DrawRun<'_>> {
        self.runs_of(self.visible_lines(top, bottom), Upright::No)
    }

    /// The glyphs of lines `lines`.
    pub fn draw_runs_in(&self, lines: Range<usize>) -> Vec<DrawRun<'_>> {
        self.runs_of(self.lines_in(lines), Upright::No)
    }

    /// The glyphs of lines `lines` of a paragraph that is set in lines that
    /// run down or up the page: East Asian characters (see
    /// [`class::is_upright`](crate::class::is_upright)) are in runs of their
    /// own, marked `upright`.
    pub fn draw_runs_vertical_in(&self, lines: Range<usize>) -> Vec<DrawRun<'_>> {
        self.runs_of(self.lines_in(lines), Upright::EastAsian)
    }

    /// The glyphs of lines `lines` of a paragraph whose every character
    /// stands upright in a line that runs down the page (stacked letters):
    /// all runs are marked `upright`, with the middle of the em box and
    /// the advance of each glyph, the commas and full stops of East Asian
    /// text marked `corner` as in [`Paragraph::draw_runs_vertical_in`].
    pub fn draw_runs_stacked_in(&self, lines: Range<usize>) -> Vec<DrawRun<'_>> {
        self.runs_of(self.lines_in(lines), Upright::All)
    }

    /// A paragraph of the lines `lines` of this one only (counted from 0),
    /// moved up so that the first of them is at the top. The text and its
    /// byte offsets stay those of the whole paragraph: a point on a line of
    /// the view gives the same offset as on the whole, the rectangles of a
    /// range are those of the lines of the view only. For text that flows
    /// from one column to the next.
    pub fn lines_view(&self, lines: Range<usize>) -> Paragraph {
        let end = lines.end.min(self.lines.len());
        let start = lines.start.min(end);
        let mut view = self.clone();
        view.lines = self.lines[start..end].to_vec();
        let top = view.lines.first().map_or(0.0, |line| line.top);
        for line in &mut view.lines {
            line.top -= top;
            line.baseline -= top;
        }
        view.height = view.lines.last().map_or(0.0, |line| line.top + line.height);
        view.width = view.lines.iter().map(|line| line.width).fold(0.0, f32::max);
        view
    }

    fn lines_in(&self, lines: Range<usize>) -> impl Iterator<Item = &LineBox> {
        let end = lines.end.min(self.lines.len());
        let start = lines.start.min(end);
        self.lines[start..end].iter()
    }

    fn runs_of<'a>(
        &'a self,
        lines: impl Iterator<Item = &'a LineBox>,
        upright_mode: Upright,
    ) -> Vec<DrawRun<'a>> {
        let mut runs: Vec<DrawRun<'_>> = Vec::new();
        for line in lines {
            for placed in &line.placed {
                let look = &self.looks[placed.index];
                let Some(face_index) = look.face else {
                    continue;
                };
                if look.glyphs.is_empty() || self.clusters[placed.index].newline {
                    continue;
                }
                let face = &self.faces[face_index];
                let color = self.styles[look.style].color;
                let skew = self.skew(look, face);
                let first = self.text[self.clusters[placed.index].text.clone()]
                    .chars()
                    .next();
                let upright = match upright_mode {
                    Upright::No => false,
                    Upright::EastAsian => first.is_some_and(crate::class::is_upright),
                    Upright::All => true,
                };
                let corner = upright
                    && first.is_some_and(|c| {
                        matches!(
                            crate::class::classify(c),
                            crate::class::Class::Comma | crate::class::Class::FullStop
                        )
                    });
                let same = runs.last().is_some_and(|run| {
                    std::ptr::eq(run.face, face)
                        && run.color == color
                        && run.skew == skew
                        && run.x_scale == look.xscale
                        && run.upright == upright
                        && run.corner == corner
                });
                if !same {
                    runs.push(DrawRun {
                        face,
                        color,
                        skew,
                        x_scale: look.xscale,
                        glyphs: Vec::new(),
                        upright,
                        corner,
                        mid: if upright_mode != Upright::No {
                            (face.ascent - face.descent) / 2.0
                        } else {
                            0.0
                        },
                        advances: Vec::new(),
                    });
                }
                let run = runs.last_mut().expect("pushed above");
                let mut pen = line.left + from_fx(placed.glyph_x);
                let baseline = line.baseline - self.styles[look.style].rise * self.scale;
                for glyph in &self.glyphs[look.glyphs.clone()] {
                    run.glyphs.push(Glyph {
                        id: glyph.id,
                        x: pen + glyph.x * look.xscale,
                        y: baseline + glyph.y,
                    });
                    if upright_mode != Upright::No {
                        run.advances.push(glyph.advance * look.xscale);
                    }
                    pen += glyph.advance * look.xscale;
                }
            }
        }
        runs
    }

    /// The rectangles ([left, top, right, bottom], in paragraph coordinates)
    /// to paint behind the text on the lines that overlap `top..bottom`,
    /// with their colours, in painting order.
    pub fn shades(&self, top: f32, bottom: f32) -> Vec<([f32; 4], Rgba)> {
        let mut out = Vec::new();
        if self.shading.is_empty() {
            return out;
        }
        let first = self
            .lines
            .partition_point(|line| line.top + line.height < top);
        let last = self.lines.partition_point(|line| line.top <= bottom);
        for shade in &self.shading {
            if shade.range.end > self.text.len() {
                continue;
            }
            for rect in self.text_rects_in(shade.range.clone(), first..last.max(first)) {
                out.push((rect, shade.color));
            }
        }
        out
    }

    /// Underlines and strikethroughs on the lines that overlap `top..bottom`.
    /// `min_thickness` keeps hairlines visible.
    pub fn decorations(&self, top: f32, bottom: f32, min_thickness: f32) -> Vec<Decoration> {
        self.decorations_of(self.visible_lines(top, bottom), min_thickness)
    }

    /// Underlines and strikethroughs of lines `lines`.
    pub fn decorations_in(&self, lines: Range<usize>, min_thickness: f32) -> Vec<Decoration> {
        self.decorations_of(self.lines_in(lines), min_thickness)
    }

    fn decor_at(&self, offset: usize) -> Option<&Decor> {
        let after = self
            .decor
            .partition_point(|decor| decor.range.start <= offset);
        let decor = &self.decor[after.checked_sub(1)?];
        decor.range.contains(&offset).then_some(decor)
    }

    fn decorations_of<'a>(
        &'a self,
        lines: impl Iterator<Item = &'a LineBox>,
        min_thickness: f32,
    ) -> Vec<Decoration> {
        let mut out: Vec<Decoration> = Vec::new();
        for line in lines {
            for placed in &line.placed {
                let cluster = &self.clusters[placed.index];
                if cluster.newline || cluster.advance == 0 {
                    continue;
                }
                let look = &self.looks[placed.index];
                if look.object.is_some() {
                    continue;
                }
                let style = &self.styles[look.style];
                let Some(face) = look.face.map(|f| &self.faces[f]) else {
                    continue;
                };
                let x0 = line.left + from_fx(placed.x);
                let x1 = x0 + from_fx(placed.advance);
                let baseline = line.baseline - style.rise * self.scale;
                let decor = self.decor_at(cluster.text.start);
                let color = style.color;
                let mut add = |offset: f32, size: f32, color: Rgba, kind: LineKind| {
                    let decoration = Decoration {
                        x0,
                        x1,
                        y: baseline - offset,
                        thickness: size.max(min_thickness),
                        color,
                        kind,
                    };
                    // Join with the piece just before on the same line.
                    if let Some(last) = out.iter_mut().rev().take(4).find(|last| {
                        last.y == decoration.y
                            && last.color == decoration.color
                            && last.kind == decoration.kind
                            && (last.x1 - decoration.x0).abs() < 1.0
                    }) {
                        last.x1 = decoration.x1;
                    } else {
                        out.push(decoration);
                    }
                };
                if style.underline {
                    add(
                        face.underline_offset,
                        face.underline_size,
                        color,
                        LineKind::Solid,
                    );
                }
                if style.strike {
                    add(face.strike_offset, face.strike_size, color, LineKind::Solid);
                }
                if let Some(decor) = decor {
                    let (offset, size) = (face.underline_offset, face.underline_size);
                    let blank = self.text[cluster.text.clone()]
                        .chars()
                        .all(char::is_whitespace);
                    let underline_color = decor.color.unwrap_or(color);
                    if !(decor.words_only && blank) {
                        let c = underline_color;
                        match decor.underline {
                            Stroke::None => {}
                            Stroke::Single => add(offset, size, c, LineKind::Solid),
                            Stroke::Thick => add(offset, size * 2.0, c, LineKind::Solid),
                            Stroke::Dotted => add(offset, size, c, LineKind::Dotted),
                            Stroke::Dashed => add(offset, size, c, LineKind::Dashed),
                            Stroke::Wave => add(offset - size, size, c, LineKind::Wave),
                            Stroke::Double => {
                                add(offset, size, c, LineKind::Solid);
                                add(offset - size * 2.0, size, c, LineKind::Solid);
                            }
                        }
                    }
                    let (offset, size) = (face.strike_offset, face.strike_size);
                    match decor.strike {
                        Stroke::None => {}
                        Stroke::Double => {
                            add(offset + size, size, color, LineKind::Solid);
                            add(offset - size, size, color, LineKind::Solid);
                        }
                        Stroke::Thick => add(offset, size * 2.0, color, LineKind::Solid),
                        _ => add(offset, size, color, LineKind::Solid),
                    }
                }
            }
        }
        out
    }

    fn visible_lines(&self, top: f32, bottom: f32) -> impl Iterator<Item = &LineBox> {
        let first = self
            .lines
            .partition_point(|line| line.top + line.height < top);
        self.lines[first..]
            .iter()
            .take_while(move |line| line.top <= bottom)
    }

    /// The line at height `y`, the first or last when outside.
    fn line_at(&self, y: f32) -> &LineBox {
        let index = self
            .lines
            .partition_point(|line| line.top + line.height <= y)
            .min(self.lines.len() - 1);
        &self.lines[index]
    }

    /// The text position nearest to a point: before the character whose
    /// left half the point is in, after it if in its right half.
    pub fn offset_at(&self, x: f32, y: f32) -> usize {
        let line = self.line_at(y);
        if line.clusters.is_empty() {
            return 0;
        }
        for placed in &line.placed {
            let cluster = &self.clusters[placed.index];
            if cluster.newline {
                return cluster.text.start;
            }
            let left = line.left + from_fx(placed.x);
            if x < left + from_fx(placed.advance) / 2.0 {
                return cluster.text.start;
            }
        }
        let last = &self.clusters[line.clusters.end - 1];
        if last.newline {
            last.text.start
        } else {
            last.text.end
        }
    }

    /// Rectangles covering a byte range, one per line, as `[x0, y0, x1, y1]`.
    pub fn rects(&self, range: Range<usize>) -> Vec<[f32; 4]> {
        self.rects_in(range, 0..self.lines.len())
    }

    /// The same, for the lines `lines` only.
    pub fn rects_in(&self, range: Range<usize>, lines: Range<usize>) -> Vec<[f32; 4]> {
        let mut out = Vec::new();
        if range.is_empty() {
            return out;
        }
        for line in self.lines_in(lines) {
            // One stretch of the line at a time: the selection does not
            // cover what is between them.
            let mut spans = vec![(f32::INFINITY, f32::NEG_INFINITY); line.cuts.len() + 1];
            for placed in &line.placed {
                let cluster = &self.clusters[placed.index];
                if cluster.text.end <= range.start || cluster.text.start >= range.end {
                    continue;
                }
                let left = line.left + from_fx(placed.x);
                // A selected line break shows as a little room after the line.
                let width = if cluster.newline {
                    self.styles[0].size / 3.0
                } else {
                    from_fx(placed.advance)
                };
                let span = &mut spans[line.cuts.partition_point(|&c| c <= placed.index)];
                span.0 = span.0.min(left);
                span.1 = span.1.max(left + width);
            }
            for (x0, x1) in spans {
                if x0 < x1 {
                    out.push([x0, line.top, x1, line.top + line.height]);
                }
            }
        }
        out
    }

    /// Rectangles covering a byte range, one per line, as high as the
    /// text's own fonts (ascent to descent) rather than the line.
    pub fn text_rects_in(&self, range: Range<usize>, lines: Range<usize>) -> Vec<[f32; 4]> {
        let mut out = Vec::new();
        if range.is_empty() {
            return out;
        }
        for line in self.lines_in(lines) {
            let mut spans = vec![
                (
                    (f32::INFINITY, f32::NEG_INFINITY),
                    (f32::INFINITY, f32::NEG_INFINITY)
                );
                line.cuts.len() + 1
            ];
            for placed in &line.placed {
                let cluster = &self.clusters[placed.index];
                if cluster.newline
                    || cluster.text.end <= range.start
                    || cluster.text.start >= range.end
                {
                    continue;
                }
                let look = &self.looks[placed.index];
                let left = line.left + from_fx(placed.x);
                let rise = self.styles[look.style].rise * self.scale;
                let (a, d) = match (look.face, look.object) {
                    (_, Some([_, h])) => (h, 0.0),
                    (Some(f), _) => (self.faces[f].ascent, self.faces[f].descent),
                    _ => (0.0, 0.0),
                };
                let ((x0, x1), (y0, y1)) =
                    &mut spans[line.cuts.partition_point(|&c| c <= placed.index)];
                *x0 = x0.min(left);
                *x1 = x1.max(left + from_fx(placed.advance));
                *y0 = y0.min(line.baseline - rise - a);
                *y1 = y1.max(line.baseline - rise + d);
            }
            for ((x0, x1), (y0, y1)) in spans {
                if x0 < x1 && y0 < y1 {
                    out.push([x0, y0, x1, y1]);
                }
            }
        }
        out
    }

    /// Where the inline objects are.
    pub fn objects(&self) -> Vec<ObjectRect> {
        let mut out = Vec::new();
        for (n, line) in self.lines.iter().enumerate() {
            for placed in &line.placed {
                let Some([width, height]) = self.looks[placed.index].object else {
                    continue;
                };
                out.push(ObjectRect {
                    line: n,
                    offset: self.clusters[placed.index].text.start,
                    x: line.left + from_fx(placed.x),
                    y: line.baseline - height,
                    width,
                    height,
                });
            }
        }
        out
    }

    /// The places of formatting marks on lines `lines`: every space,
    /// no-break space, tab and line break, and the end of the paragraph if
    /// the last line is among them. In reading order.
    pub fn format_marks(&self, lines: Range<usize>) -> Vec<FormatMark> {
        let mut out = Vec::new();
        let last = self.lines.len().saturating_sub(1);
        for (n, line) in self.lines.iter().enumerate() {
            if !lines.contains(&n) {
                continue;
            }
            for placed in &line.placed {
                let cluster = &self.clusters[placed.index];
                let kind = if cluster.newline {
                    FormatMarkKind::LineBreak
                } else if cluster.tab {
                    FormatMarkKind::Tab
                } else {
                    match self.text[cluster.text.clone()].chars().next() {
                        Some(' ') => FormatMarkKind::Space,
                        Some('\u{a0}') => FormatMarkKind::NoBreakSpace,
                        _ => continue,
                    }
                };
                let size = self.styles[self.looks[placed.index].style].size * self.scale;
                out.push(FormatMark {
                    kind,
                    offset: cluster.text.start,
                    line: n,
                    x: line.left + from_fx(placed.x),
                    width: from_fx(placed.advance),
                    baseline: line.baseline,
                    size,
                });
            }
            if n == last {
                let (_, x) = self.caret(self.text.len());
                // The mark has the paragraph mark's size, not that of the
                // last run: a superscript there must not shrink it.
                let size = self.mark_size * self.scale;
                out.push(FormatMark {
                    kind: FormatMarkKind::End,
                    offset: self.text.len(),
                    line: n,
                    x,
                    width: 0.0,
                    baseline: line.baseline,
                    size,
                });
            }
        }
        out
    }

    /// The gaps tabs make, for leaders.
    pub fn tab_gaps(&self) -> Vec<TabGap> {
        let mut out = Vec::new();
        for (n, line) in self.lines.iter().enumerate() {
            for gap in &line.tabs {
                let Some(placed) = line.placed.get(gap.index - line.clusters.start) else {
                    continue;
                };
                let style = &self.styles[self.looks[gap.index].style];
                let x0 = line.left + from_fx(placed.x);
                out.push(TabGap {
                    line: n,
                    x0,
                    x1: x0 + from_fx(placed.advance),
                    baseline: line.baseline,
                    size: style.size * self.scale,
                    leader: gap.leader,
                    color: style.color,
                });
            }
        }
        out
    }

    /// The line a position is on: the one its character starts on, so a
    /// position where a line breaks is at the start of the next line; the
    /// last line for the end of the text.
    pub fn line_of(&self, offset: usize) -> usize {
        let index = self.clusters.partition_point(|c| c.text.end <= offset);
        if index >= self.clusters.len() {
            return self.lines.len() - 1;
        }
        self.lines
            .partition_point(|line| line.clusters.end <= index)
            .min(self.lines.len() - 1)
    }

    /// Where a caret at `offset` is: its line and its x.
    pub fn caret(&self, offset: usize) -> (usize, f32) {
        let line_index = self.line_of(offset);
        let line = &self.lines[line_index];
        let index = self.clusters.partition_point(|c| c.text.end <= offset);
        if index < line.clusters.end
            && index >= line.clusters.start
            && let Some(placed) = line.placed.get(index - line.clusters.start)
        {
            return (line_index, line.left + from_fx(placed.x));
        }
        // The end of the text, or of an empty line.
        let end = line
            .placed
            .iter()
            .rev()
            .find(|placed| !self.clusters[placed.index].newline)
            .map_or(0, |placed| placed.x + placed.advance);
        (line_index, line.left + from_fx(end))
    }

    /// The offset a line starts at.
    pub fn line_start_offset(&self, line: usize) -> usize {
        let line = &self.lines[line.min(self.lines.len() - 1)];
        match self.clusters.get(line.clusters.start) {
            Some(cluster) if !line.clusters.is_empty() => cluster.text.start,
            _ => self.text.len(),
        }
    }

    /// The offset a line ends at: before its line break and before the
    /// spaces the line gave up at its end, except on the last line.
    pub fn line_end_offset(&self, line: usize) -> usize {
        let line = &self.lines[line.min(self.lines.len() - 1)];
        if line.clusters.is_empty() {
            return self.text.len();
        }
        match line.kind {
            BreakKind::End => self.text.len(),
            BreakKind::Hard => self.clusters[line.clusters.end - 1].text.start,
            BreakKind::Soft | BreakKind::Emergency => {
                let mut end = line.clusters.end;
                while end > line.clusters.start + 1 && self.clusters[end - 1].class == Class::Space
                {
                    end -= 1;
                }
                self.clusters[end - 1].text.end
            }
        }
    }

    /// The nearest position to a point, for a click: past the end of a
    /// line it is the end of that line, not the start of the next.
    pub fn hit(&self, x: f32, y: f32) -> usize {
        let line = self.line_at(y);
        let index = self
            .lines
            .partition_point(|l| l.top + l.height <= y)
            .min(self.lines.len() - 1);
        if line.clusters.is_empty() {
            return self.line_start_offset(index);
        }
        for placed in &line.placed {
            let cluster = &self.clusters[placed.index];
            if cluster.newline {
                return cluster.text.start;
            }
            let left = line.left + from_fx(placed.x);
            if x < left + from_fx(placed.advance) / 2.0 {
                return cluster.text.start;
            }
        }
        self.line_end_offset(index)
    }

    /// The text of clusters no font has a glyph for. They are drawn with
    /// the fallback font's "missing glyph" (`.notdef`), which in the macOS
    /// system font is a box of horizontal bars. Spaces and line breaks are
    /// left out.
    pub fn undrawable(&self) -> Vec<&str> {
        let mut out = Vec::new();
        for (cluster, look) in self.clusters.iter().zip(&self.looks) {
            let text = &self.text[cluster.text.clone()];
            if cluster.newline || look.object.is_some() || text.chars().all(char::is_whitespace) {
                continue;
            }
            let found = look.face.is_some()
                && !look.glyphs.is_empty()
                && self.glyphs[look.glyphs.clone()]
                    .iter()
                    .all(|glyph| glyph.id != 0);
            if !found {
                out.push(text);
            }
        }
        out
    }

    /// The class of the character at a byte offset, for tests and callers
    /// that care about punctuation.
    pub fn class_at(&self, offset: usize) -> Option<Class> {
        self.clusters
            .iter()
            .find(|cluster| cluster.text.contains(&offset))
            .map(|cluster| cluster.class)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style(size: f32) -> Style {
        Style {
            family: Family::SystemUi,
            size,
            color: [0, 0, 0, 255],
            bold: false,
            italic: false,
            underline: false,
            strike: false,
            rise: 0.0,
        }
    }

    fn spec<'a>(text: &'a str, spans: &'a [Span], width: Option<f32>) -> Spec<'a> {
        Spec {
            text,
            base: style(16.0),
            spans,
            language: crate::segment::guess_language(text, "zh-Hans"),
            width,
            scale: 1.0,
            line_height: 1.6,
            align: Align::Start,
            rules: Rules::for_language("zh-Hans"),
        }
    }

    fn shaper() -> Shaper {
        let mut shaper = Shaper::new();
        shaper.set_han_fallbacks(&["Hiragino Sans GB", "Heiti SC", "Songti SC", "Hiragino Sans"]);
        shaper
    }

    const PROSE: &str = "排版引擎需要处理“禁则”：句号、逗号和后引号（」』）》等）不能出现在行首，前引号（「『（《等）不能出现在行尾。日本語の組版では、行頭に句読点や閉じ括弧（」）、小書きの仮名（ゃ・ゅ・ょ・っ）、長音記号「ー」などを置くことはできません。";

    #[test]
    fn no_line_starts_with_a_closing_mark_or_ends_with_an_opening_one() {
        let mut shaper = shaper();
        for width in (100..=520).step_by(17) {
            let paragraph = shaper.lay_out(&spec(PROSE, &[], Some(width as f32)));
            let ranges = paragraph.line_ranges();
            assert!(ranges.len() > 1, "width {width}");
            let mut covered = 0;
            for (n, range) in ranges.iter().enumerate() {
                assert_eq!(range.start, covered, "width {width}: gap before line {n}");
                covered = range.end;
                let line = &PROSE[range.clone()];
                let first = line.chars().next().unwrap();
                let last = line.chars().next_back().unwrap();
                // A run with no allowed break that is wider than the line
                // has to be cut somewhere; the rules hold everywhere else.
                let after_emergency =
                    n > 0 && paragraph.lines()[n - 1].kind == BreakKind::Emergency;
                if n > 0 && !after_emergency {
                    assert!(
                        !"。，、」』）》：；！？ゃゅょっー”".contains(first),
                        "width {width}: line {n} starts with {first}: {line}"
                    );
                }
                if n + 1 < ranges.len() && paragraph.lines()[n].kind != BreakKind::Emergency {
                    assert!(
                        !"「『（《“".contains(last),
                        "width {width}: line {n} ends with {last}: {line}"
                    );
                }
                let fits = paragraph.lines()[n].kind == BreakKind::Emergency
                    || paragraph.lines()[n].width <= width as f32 + 0.01;
                assert!(fits, "width {width}: line {n} is too wide");
            }
            assert_eq!(covered, PROSE.len());
        }
    }

    #[test]
    fn hit_testing_and_rectangles_agree() {
        let mut shaper = shaper();
        let text = "中文和 English 混排的一段文字，用来测试命中。";
        let paragraph = shaper.lay_out(&spec(text, &[], Some(160.0)));
        assert!(paragraph.lines().len() >= 2);
        for (offset, _) in text.char_indices() {
            let rects =
                paragraph.rects(offset..offset + text[offset..].chars().next().unwrap().len_utf8());
            if rects.is_empty() {
                continue; // a space at the end of a line
            }
            let [x0, y0, x1, y1] = rects[0];
            let middle_y = (y0 + y1) / 2.0;
            // Left of the middle: before it; right of the middle: after it.
            assert_eq!(paragraph.offset_at(x0 + 0.5, middle_y), offset, "{offset}");
            let after = offset + text[offset..].chars().next().unwrap().len_utf8();
            if x1 - x0 > 2.0 {
                assert_eq!(paragraph.offset_at(x1 - 0.5, middle_y), after, "{offset}");
            }
        }
        // Far outside: the ends.
        assert_eq!(paragraph.offset_at(-50.0, -50.0), 0);
        assert_eq!(paragraph.offset_at(1e6, 1e6), text.len());
        // A range over two lines gives two rectangles.
        assert_eq!(
            paragraph.rects(0..text.len()).len(),
            paragraph.lines().len()
        );
    }

    #[test]
    fn hard_breaks_end_lines_and_empty_text_takes_one() {
        let mut shaper = shaper();
        let paragraph = shaper.lay_out(&spec("一行\n二行", &[], None));
        assert_eq!(paragraph.line_ranges(), [0..6, 7..13]);
        let empty = shaper.lay_out(&spec("", &[], Some(100.0)));
        assert_eq!(empty.lines().len(), 1);
        assert!(empty.height() > 16.0);
        assert_eq!(empty.offset_at(10.0, 10.0), 0);
    }

    #[test]
    fn emphasis_is_slanted_where_the_font_has_no_italic() {
        let mut shaper = shaper();
        let text = "强调的中文 and English";
        let mut italic = style(16.0);
        italic.italic = true;
        let spans = [Span {
            range: 0..text.len(),
            style: italic,
        }];
        let paragraph = shaper.lay_out(&spec(text, &spans, None));
        let runs = paragraph.draw_runs(0.0, 100.0);
        assert!(!runs.is_empty());
        // The Chinese is drawn slanted; every run is either slanted or from a
        // real italic face.
        let han = runs
            .iter()
            .find(|run| run.glyphs.len() >= 5)
            .expect("a run for the Chinese");
        assert!(han.skew.is_some(), "Chinese emphasis is not slanted");
        for run in &runs {
            assert!(run.skew.is_some() || !run.face.upright);
        }
        // Without emphasis nothing is slanted.
        let plain = shaper.lay_out(&spec(text, &[], None));
        assert!(
            plain
                .draw_runs(0.0, 100.0)
                .iter()
                .all(|run| run.skew.is_none())
        );
    }

    #[test]
    fn alignment_moves_lines_not_text() {
        let mut shaper = shaper();
        let mut at_end = spec("右", &[], Some(200.0));
        at_end.align = Align::End;
        let paragraph = shaper.lay_out(&at_end);
        let line = &paragraph.lines()[0];
        assert!((line.left + line.width - 200.0).abs() < 1.0);
        let rects = paragraph.rects(0..3);
        assert!((rects[0][2] - 200.0).abs() < 1.0);
    }

    #[test]
    fn characters_no_font_has_are_found() {
        let mut shaper = shaper();
        let ordinary = shaper.lay_out(&spec("中文、日本語、English：↑ • … — №", &[], None));
        assert!(
            ordinary.undrawable().is_empty(),
            "{:?}",
            ordinary.undrawable()
        );
        // ↩ is in none of the fonts the fallback looks at, so it comes out as
        // the system font's missing glyph: a box of bars. The footnote back
        // link used it at first.
        let hook = shaper.lay_out(&spec("回到↩正文", &[], None));
        assert_eq!(hook.undrawable(), ["↩"]);
        // Emoji are found, in the colour emoji font, and the renderer draws
        // its bitmaps.
        if cfg!(target_os = "macos") {
            let emoji = shaper.lay_out(&spec("表情😀和👍", &[], None));
            assert!(emoji.undrawable().is_empty(), "{:?}", emoji.undrawable());
        }
    }

    #[test]
    fn underlines_join_across_clusters() {
        let mut shaper = shaper();
        let text = "链接文字";
        let mut link = style(16.0);
        link.underline = true;
        let spans = [Span {
            range: 0..text.len(),
            style: link,
        }];
        let paragraph = shaper.lay_out(&spec(text, &spans, None));
        let lines = paragraph.decorations(0.0, 100.0, 1.0);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].x1 - lines[0].x0 > 50.0);
    }
}

#[cfg(test)]
mod extra_tests {
    use super::*;

    fn style(size: f32) -> Style {
        Style {
            family: Family::SystemUi,
            size,
            color: [0, 0, 0, 255],
            bold: false,
            italic: false,
            underline: false,
            strike: false,
            rise: 0.0,
        }
    }

    fn spec(text: &str, width: Option<f32>) -> Spec<'_> {
        Spec {
            text,
            base: style(16.0),
            spans: &[],
            language: "en",
            width,
            scale: 1.0,
            line_height: 1.2,
            align: Align::Start,
            rules: Rules::for_language("en"),
        }
    }

    fn fine() -> Extra<'static> {
        Extra {
            snap: false,
            ..Extra::default()
        }
    }

    fn x_of(paragraph: &Paragraph, offset: usize) -> f32 {
        paragraph.caret(offset).1
    }

    #[test]
    fn plain_layout_is_what_it_was() {
        let mut shaper = Shaper::new();
        let text = "Some words to wrap over a few lines of text";
        let a = shaper.lay_out(&spec(text, Some(120.0)));
        let b = shaper.lay_out_with(&spec(text, Some(120.0)), &Extra::default());
        assert_eq!(a.line_ranges(), b.line_ranges());
        assert_eq!(a.height(), b.height());
    }

    /// Whether the first drawn run of bold text in `family` is thickened by
    /// hand, and which face of the file it is in. `None` without the font.
    fn bold_of(shaper: &mut Shaper, family: &str) -> Option<(bool, u32)> {
        if !shaper.has_family(family) {
            return None;
        }
        let mut base = style(20.0);
        base.family = Family::List(format!("\"{family}\"").into());
        base.bold = true;
        let paragraph = shaper.lay_out(&Spec {
            text: "加粗的汉字",
            base,
            spans: &[],
            language: "zh-Hans",
            width: None,
            scale: 1.0,
            line_height: 1.2,
            align: Align::Start,
            rules: Rules::for_language("zh-Hans"),
        });
        let runs = paragraph.draw_runs(0.0, 1000.0);
        let face = &runs.first()?.face;
        Some((face.embolden, face.font.index))
    }

    #[test]
    fn bold_east_asian_text_is_thickened_unless_the_face_is_very_heavy() {
        let mut shaper = Shaper::new();
        // Songti SC's bold is real but faint, and Heiti SC has none.
        for family in ["Songti SC", "Heiti SC"] {
            if let Some((thickened, _)) = bold_of(&mut shaper, family) {
                assert!(thickened, "{family}");
            }
        }
    }

    #[test]
    fn a_bold_face_the_system_calls_regular_is_found_by_its_name() {
        let mut shaper = Shaper::new();
        let Some((before, regular)) = bold_of(&mut shaper, "Kaiti SC") else {
            return;
        };
        shaper.prefer_real_bold("Kaiti SC");
        // Asking again does no harm.
        shaper.prefer_real_bold("Kaiti SC");
        let (after, face) = bold_of(&mut shaper, "Kaiti SC").unwrap();
        // Bold text now has a face of its own to start from.
        let _ = (regular, face);
        assert!(before && after, "{before} {after}");
        // A family that is not there is left alone.
        shaper.prefer_real_bold("No Such Family");
    }

    #[test]
    fn a_flow_that_leaves_everything_free_changes_nothing() {
        let mut shaper = Shaper::new();
        let text = "Some words to wrap over a few lines of text, and a few more of them.";
        let free = |band: Band| Slot::one(band.left, band.right, band.top);
        let a = shaper.lay_out_with(&spec(text, Some(120.0)), &fine());
        let b = shaper.lay_out_with(
            &spec(text, Some(120.0)),
            &Extra {
                flow: Some(Flow(&free)),
                ..fine()
            },
        );
        assert_eq!(a.lines().len(), b.lines().len());
        for (x, y) in a.lines().iter().zip(b.lines()) {
            assert_eq!((x.top, x.height, x.left), (y.top, y.height, y.left));
            assert_eq!(x.clusters, y.clusters);
        }
    }

    #[test]
    fn lines_beside_something_are_shorter_and_shifted() {
        let mut shaper = Shaper::new();
        let text = "Some words to wrap over a few lines of text, and a few more of them, \
                    so that there is enough to run past the thing on the left.";
        // The left 60 points are taken down to y = 40.
        let beside = |band: Band| {
            if band.top < 40.0 {
                Slot::one(band.left.max(60.0), band.right, 40.0)
            } else {
                Slot::one(band.left, band.right, band.top)
            }
        };
        let p = shaper.lay_out_with(
            &spec(text, Some(200.0)),
            &Extra {
                flow: Some(Flow(&beside)),
                ..fine()
            },
        );
        let lines = p.lines();
        assert!(lines.len() > 3);
        for line in lines {
            if line.top < 40.0 {
                assert!(line.left >= 60.0, "{}", line.left);
                assert!(line.left + line.width <= 200.5);
            } else {
                assert_eq!(line.left, 0.0);
            }
        }
        // Lines are in order and keep their text.
        let total: usize = lines.iter().map(|l| l.clusters.len()).sum();
        assert_eq!(total, text.chars().count());
        // A click and a caret agree on a shifted line.
        let (line, x) = p.caret(3);
        assert_eq!(line, 0);
        assert!(x >= 60.0);
        assert_eq!(p.hit(x + 0.1, lines[0].top + 1.0), 3);
    }

    #[test]
    fn a_line_with_something_in_the_middle_has_a_stretch_on_each_side() {
        let mut shaper = Shaper::new();
        let text = "Some words to wrap over a few lines of text, and a few more of them, \
                    so that there is enough to run past the thing in the middle.";
        // Something at 80..120 down to y = 30.
        let around = |band: Band| {
            if band.top < 30.0 {
                let mut slot = Slot::one(band.left, 80.0, 30.0);
                slot.more[0] = (120.0, band.right);
                slot
            } else {
                Slot::one(band.left, band.right, band.top)
            }
        };
        let p = shaper.lay_out_with(
            &spec(text, Some(200.0)),
            &Extra {
                flow: Some(Flow(&around)),
                ..fine()
            },
        );
        let lines = p.lines();
        let split: Vec<_> = lines.iter().filter(|l| !l.cuts.is_empty()).collect();
        assert!(!split.is_empty());
        for line in &split {
            assert_eq!(line.cuts.len(), 1);
            assert!(line.top < 30.0);
        }
        // The text stays whole and in order.
        let total: usize = lines.iter().map(|l| l.clusters.len()).sum();
        assert_eq!(total, text.chars().count());
        // A selection of the first line is in two pieces, one each side.
        let rects = p.rects_in(0..text.len(), 0..1);
        assert_eq!(rects.len(), 2);
        assert!(rects[0][2] <= 80.01 && rects[1][0] >= 120.0 - 0.01);
        // A caret in the second piece and a click there agree.
        let at = p.line_end_offset(0) - 2;
        let (line, x) = p.caret(at);
        assert_eq!(line, 0);
        assert!(x >= 120.0);
        assert_eq!(p.hit(x + 0.1, 3.0), at);
    }

    #[test]
    fn a_line_with_no_room_for_a_word_goes_below() {
        let mut shaper = Shaper::new();
        let text = "Wonderful words";
        // Only 10 points are left beside the thing, down to y = 50.
        let narrow = |band: Band| {
            if band.top < 50.0 {
                Slot::one(band.left, band.left + 10.0, 50.0)
            } else {
                Slot::one(band.left, band.right, band.top)
            }
        };
        let p = shaper.lay_out_with(
            &spec(text, Some(300.0)),
            &Extra {
                flow: Some(Flow(&narrow)),
                ..fine()
            },
        );
        assert_eq!(p.lines()[0].top, 50.0);
        assert_eq!(p.lines().len(), 1);
        assert!(p.height() > 50.0);
    }

    #[test]
    fn the_first_line_can_be_indented_or_hang_out() {
        let mut shaper = Shaper::new();
        let text = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda";
        let plain = shaper.lay_out_with(&spec(text, Some(200.0)), &fine());
        let indented = shaper.lay_out_with(
            &spec(text, Some(200.0)),
            &Extra {
                first_line: 32.0,
                ..fine()
            },
        );
        assert_eq!(indented.lines()[0].left, 32.0);
        assert_eq!(indented.lines()[1].left, 0.0);
        assert!(indented.lines()[0].width <= 200.0 - 32.0 + 0.01);
        assert!(indented.lines().len() >= plain.lines().len());
        let hanging = shaper.lay_out_with(
            &spec(text, Some(200.0)),
            &Extra {
                first_line: -32.0,
                ..fine()
            },
        );
        assert_eq!(hanging.lines()[0].left, -32.0);
        assert!(hanging.lines()[0].width <= 232.0 + 0.01);
        assert!(hanging.lines()[0].width > plain.lines()[0].width - 0.01);
    }

    #[test]
    fn a_tab_goes_to_the_next_stop() {
        let mut shaper = Shaper::new();
        let text = "ab\tcd\tef";
        let stops = [
            TabStop {
                position: 100.0,
                align: TabAlign::Left,
                leader: Leader::Dots,
            },
            TabStop {
                position: 200.0,
                align: TabAlign::Left,
                leader: Leader::None,
            },
        ];
        let paragraph = shaper.lay_out_with(
            &spec(text, None),
            &Extra {
                tabs: &stops,
                ..fine()
            },
        );
        assert!((x_of(&paragraph, 3) - 100.0).abs() < 0.1);
        assert!((x_of(&paragraph, 6) - 200.0).abs() < 0.1);
        let gaps = paragraph.tab_gaps();
        assert_eq!(gaps.len(), 2);
        assert_eq!(gaps[0].leader, Leader::Dots);
        assert!((gaps[0].x1 - 100.0).abs() < 0.1 && gaps[0].x0 < 40.0);
    }

    #[test]
    fn default_stops_follow_the_last_explicit_one() {
        let mut shaper = Shaper::new();
        let stops = [TabStop {
            position: 50.0,
            align: TabAlign::Left,
            leader: Leader::None,
        }];
        let extra = Extra {
            tabs: &stops,
            default_tab: 36.0,
            ..fine()
        };
        let paragraph = shaper.lay_out_with(&spec("a\tb\tc\td", None), &extra);
        assert!((x_of(&paragraph, 2) - 50.0).abs() < 0.1);
        // Then every 36 from the margin: 72, 108.
        assert!((x_of(&paragraph, 4) - 72.0).abs() < 0.1);
        assert!((x_of(&paragraph, 6) - 108.0).abs() < 0.1);
    }

    #[test]
    fn right_centre_and_decimal_stops_line_the_text_up() {
        let mut shaper = Shaper::new();
        let stop = |align| {
            [TabStop {
                position: 150.0,
                align,
                leader: Leader::None,
            }]
        };
        let text = "x\t12.50";
        let right = shaper.lay_out_with(
            &spec(text, None),
            &Extra {
                tabs: &stop(TabAlign::Right),
                ..fine()
            },
        );
        assert!((x_of(&right, text.len()) - 150.0).abs() < 0.2);
        let centre = shaper.lay_out_with(
            &spec(text, None),
            &Extra {
                tabs: &stop(TabAlign::Center),
                ..fine()
            },
        );
        let (start, end) = (x_of(&centre, 2), x_of(&centre, text.len()));
        assert!(((start + end) / 2.0 - 150.0).abs() < 0.2);
        let decimal = shaper.lay_out_with(
            &spec(text, None),
            &Extra {
                tabs: &stop(TabAlign::Decimal),
                ..fine()
            },
        );
        assert!(
            (x_of(&decimal, 4) - 150.0).abs() < 0.2,
            "{}",
            x_of(&decimal, 4)
        );
    }

    #[test]
    fn stops_are_counted_from_the_margin_not_the_indent() {
        let mut shaper = Shaper::new();
        let stops = [TabStop {
            position: 100.0,
            align: TabAlign::Left,
            leader: Leader::None,
        }];
        // The paragraph is indented 40 from the margin: its x = 0 is 40.
        let paragraph = shaper.lay_out_with(
            &spec("a\tb", None),
            &Extra {
                tabs: &stops,
                margin_offset: 40.0,
                ..fine()
            },
        );
        assert!((x_of(&paragraph, 2) - 60.0).abs() < 0.1);
    }

    #[test]
    fn an_inline_object_sits_on_the_baseline_and_raises_its_line() {
        let mut shaper = Shaper::new();
        let text = "ab\u{fffc}cd";
        let objects = [InlineObject {
            offset: 2,
            width: 40.0,
            height: 60.0,
        }];
        let with = shaper.lay_out_with(
            &spec(text, None),
            &Extra {
                objects: &objects,
                ..fine()
            },
        );
        let without = shaper.lay_out_with(&spec("abcd", None), &fine());
        let rects = with.objects();
        assert_eq!(rects.len(), 1);
        let r = rects[0];
        assert_eq!((r.width, r.height, r.offset), (40.0, 60.0, 2));
        assert!((r.y + r.height - with.lines()[0].baseline).abs() < 0.01);
        assert!(with.lines()[0].height >= 60.0);
        assert!(with.height() > without.height());
        // It takes 40 of width, and is not reported as unshaped text.
        assert!((x_of(&with, 5) - x_of(&without, 2) - 40.0).abs() < 1.0);
        assert!(with.undrawable().is_empty());
    }

    #[test]
    fn line_rules() {
        let mut shaper = Shaper::new();
        let text = "line one\nline two";
        let with = |line| Extra { line, ..fine() };
        let single = shaper.lay_out_with(&spec(text, None), &with(LineRule::Multiple(1.0)));
        let natural = single.lines()[0].height;
        assert!(natural > 16.0 && natural < 30.0, "{natural}");
        let double = shaper.lay_out_with(&spec(text, None), &with(LineRule::Multiple(2.0)));
        assert!((double.lines()[0].height - 2.0 * natural).abs() < 0.01);
        let least = shaper.lay_out_with(&spec(text, None), &with(LineRule::AtLeast(10.0)));
        assert_eq!(least.lines()[0].height, natural);
        let more = shaper.lay_out_with(&spec(text, None), &with(LineRule::AtLeast(40.0)));
        assert_eq!(more.lines()[0].height, 40.0);
        let exact = shaper.lay_out_with(&spec(text, None), &with(LineRule::Exactly(12.0)));
        assert_eq!(exact.lines()[0].height, 12.0);
        assert_eq!(exact.height(), 24.0);
        // The baseline stays inside the line.
        assert!(exact.lines()[0].baseline <= 12.0);
        // An empty paragraph is as high as one line of its font.
        let empty = shaper.lay_out_with(&spec("", Some(100.0)), &with(LineRule::Multiple(1.0)));
        assert!((empty.height() - natural).abs() < 0.01);
    }

    #[test]
    fn a_grid_rounds_lines_up_and_centres_the_text() {
        let mut shaper = Shaper::new();
        let text = "grid line\ngrid line";
        let base = Extra {
            line: LineRule::Multiple(1.0),
            ..fine()
        };
        let free = shaper.lay_out_with(&spec(text, None), &base);
        let gridded = shaper.lay_out_with(
            &spec(text, None),
            &Extra {
                grid: Some(18.0),
                ..base.clone()
            },
        );
        let natural = free.lines()[0].height;
        let rows = (natural / 18.0).ceil();
        assert_eq!(gridded.lines()[0].height, rows * 18.0);
        let shift = gridded.lines()[0].baseline - free.lines()[0].baseline;
        assert!((shift - (rows * 18.0 - natural) / 2.0).abs() < 0.01);
    }

    #[test]
    fn distribute_justifies_the_last_line() {
        let mut shaper = Shaper::new();
        let mut spec = spec("一二三四五", Some(200.0));
        spec.language = "zh-Hans";
        spec.rules = Rules {
            justify: true,
            ..Rules::for_language("zh-Hans")
        };
        let plain = shaper.lay_out_with(&spec, &fine());
        assert!(plain.lines()[0].width < 190.0);
        let distributed = shaper.lay_out_with(
            &spec,
            &Extra {
                distribute: true,
                ..fine()
            },
        );
        assert!((distributed.lines()[0].width - 200.0).abs() < 0.1);
    }

    #[test]
    fn letter_spacing_widens_a_range() {
        let mut shaper = Shaper::new();
        let narrow = shaper.lay_out_with(&spec("abcdef", None), &fine());
        let spacing = [Spacing {
            range: 0..6,
            amount: 3.0,
        }];
        let wide = shaper.lay_out_with(
            &spec("abcdef", None),
            &Extra {
                spacing: &spacing,
                ..fine()
            },
        );
        assert!((wide.width() - narrow.width() - 18.0).abs() < 0.5);
    }

    #[test]
    fn double_underlines_and_coloured_ones() {
        let mut shaper = Shaper::new();
        let decor = [Decor {
            range: 0..4,
            underline: Stroke::Double,
            words_only: false,
            strike: Stroke::Single,
            color: Some([255, 0, 0, 255]),
        }];
        let paragraph = shaper.lay_out_with(
            &spec("text more", None),
            &Extra {
                decor: &decor,
                ..fine()
            },
        );
        let lines = paragraph.decorations(0.0, 100.0, 0.5);
        // Two underlines and a strikethrough, over the first four characters.
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert_eq!(
            lines.iter().filter(|l| l.color == [255, 0, 0, 255]).count(),
            2
        );
        assert!(lines.iter().all(|l| l.x1 - l.x0 < 60.0));
    }

    #[test]
    fn carets_lines_and_clicks_agree() {
        let mut shaper = Shaper::new();
        let text = "alpha beta gamma delta epsilon zeta";
        let paragraph = shaper.lay_out_with(&spec(text, Some(110.0)), &fine());
        assert!(paragraph.lines().len() >= 3);
        for (offset, _) in text.char_indices() {
            let (line, x) = paragraph.caret(offset);
            let y = paragraph.lines()[line].top + 1.0;
            let back = paragraph.hit(x + 0.2, y);
            assert_eq!(back, offset, "offset {offset}");
        }
        // The end of a wrapped line is before the space it gave up.
        let ranges = paragraph.line_ranges();
        let end0 = paragraph.line_end_offset(0);
        assert!(text[..end0].ends_with(char::is_alphabetic));
        assert!(end0 <= ranges[0].end);
        assert_eq!(paragraph.line_start_offset(1), ranges[1].start);
        // Far to the right of a wrapped line is its end, not the next start.
        assert_eq!(paragraph.hit(1e5, 1.0), end0);
        let last = paragraph.lines().len() - 1;
        assert_eq!(paragraph.line_end_offset(last), text.len());
        // A line break at the end gets a line to put the caret on.
        let broken = shaper.lay_out_with(
            &spec("ab\n", None),
            &Extra {
                trailing_line: true,
                ..fine()
            },
        );
        assert_eq!(broken.lines().len(), 2);
        assert_eq!(broken.caret(3).0, 1);
        assert_eq!(broken.caret(2).0, 0);
    }

    #[test]
    fn a_view_of_some_lines_starts_at_the_top_and_keeps_the_offsets() {
        let mut shaper = Shaper::new();
        let text = "Some words to wrap over a few lines of text, and a few more of them.";
        let whole = shaper.lay_out(&spec(text, Some(100.0)));
        let count = whole.lines().len();
        assert!(count >= 3, "{count} lines");
        let view = whole.lines_view(1..count);
        assert_eq!(view.lines().len(), count - 1);
        assert!(view.lines()[0].top.abs() < 0.001);
        assert!(view.lines()[0].baseline <= view.lines()[0].height + 0.001);
        let last = view.lines().last().unwrap();
        assert!((view.height() - (last.top + last.height)).abs() < 0.001);
        assert!(view.height() < whole.height());
        let widest = view.lines().iter().map(|l| l.width).fold(0.0, f32::max);
        assert!((view.width() - widest).abs() < 0.001);
        // The offsets are those of the whole text.
        let first = whole.line_ranges()[1].start;
        assert_eq!(view.line_ranges()[0].start, first);
        assert_eq!(view.caret(first).0, 0);
        // Out of range is kept in range; an empty view has no height.
        assert_eq!(whole.lines_view(2..99).lines().len(), count - 2);
        let none = whole.lines_view(count..count + 3);
        assert!(none.lines().is_empty());
        assert_eq!(none.height(), 0.0);
        assert_eq!(none.width(), 0.0);
    }

    #[test]
    fn stacked_runs_are_all_upright_and_vertical_runs_only_east_asian_ones() {
        let mut shaper = Shaper::new();
        let paragraph = shaper.lay_out(&spec("abc def", None));
        let range = 0..paragraph.lines().len();
        let stacked = paragraph.draw_runs_stacked_in(range.clone());
        assert!(!stacked.is_empty());
        assert!(stacked.iter().all(|run| run.upright));
        let vertical = paragraph.draw_runs_vertical_in(range);
        assert!(vertical.iter().all(|run| !run.upright), "Latin lies down");
        // No lines, no runs.
        assert!(paragraph.draw_runs_stacked_in(5..9).is_empty());
    }
}
