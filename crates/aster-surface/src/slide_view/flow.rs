//! Laying out the paragraphs of a text body: their lines, the columns the
//! lines flow through, and where each paragraph (or the part of it in one
//! column) is.
//!
//! A body is laid out as if its lines ran from left to right and stacked
//! downwards, in a rectangle `width` by `height`; a body that runs down the
//! page is laid out in a rectangle of swapped sides and turned afterwards
//! (see `turned`). What is laid out is therefore always "text space", and the
//! insets in [`Layout`] are those of text space (the shape's own are mapped
//! by `turned::local_insets`).
//!
//! Columns (`numCol`): the lines of the paragraphs flow down the first
//! column until the next line would end below the room (the rectangle's
//! height less its insets), then go on at the top of the next, left to right
//! or right to left (`rtlCol`). The last column takes what is left, even if
//! that is more than the room. A paragraph that crosses a column break is
//! several pieces: each is a [`LaidPara`] with the same `index` and a
//! [`Paragraph::lines_view`] of the lines it has.
//!
//! Text of `wordArtVert` and `wordArtVertRtl` (every character upright,
//! one under the other) is laid out with a letter spacing that makes every
//! character as long as the font is high, so that the characters stack
//! evenly: the glyphs themselves are drawn upright by `turned`.

use aster_slides::{Align as SlideAlign, EMU_PER_POINT, TextBody, TextDirection};
use aster_text::{Align, Extra, Paragraph, Rules, Shaper, Spacing, Spec};

use super::{LINE_HEIGHT, LaidPara, line_rule, runs, style};
use crate::text_surface::DEFAULT_LANGUAGE;

/// The most columns a body has (the model's own limit).
const MAX_COLUMNS: u32 = 16;

/// Everything the layout of a body depends on besides the body.
#[derive(Clone, Copy)]
pub(super) struct Layout<'a> {
    pub body: &'a TextBody,
    pub direction: TextDirection,
    /// The rectangle the text is laid out in, physical pixels, insets
    /// included (for a body that runs down the page: the height of the
    /// text area is the length of the lines).
    pub width: f64,
    pub height: f64,
    /// Left, top, right and bottom insets in text space, pixels.
    pub insets: [f64; 4],
    /// Lines break at the width. Cells measure the length of their lines
    /// with this off.
    pub wrap: bool,
    pub px_per_emu: f64,
}

impl<'a> Layout<'a> {
    /// A horizontal body in a rectangle, its own insets.
    pub fn horizontal(body: &'a TextBody, width: f64, height: f64, px_per_emu: f64) -> Self {
        Layout {
            body,
            direction: TextDirection::Horizontal,
            width,
            height,
            insets: body.insets.map(|inset| inset as f64 * px_per_emu),
            wrap: body.wrap,
            px_per_emu,
        }
    }
}

/// How the columns of a body sit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Columns {
    pub count: usize,
    pub width: f64,
    pub gap: f64,
    pub rtl: bool,
    /// Left edge of the first column of the text area.
    pub left: f64,
}

impl Columns {
    /// The left edge of column `n` (in the order the text flows).
    pub fn left_of(&self, n: usize) -> f64 {
        let slot = if self.rtl {
            self.count.saturating_sub(1 + n)
        } else {
            n
        };
        self.left + slot as f64 * (self.width + self.gap)
    }
}

/// A paragraph shaped for its column width, before it is placed.
struct Shaped {
    index: usize,
    /// `None` for an empty paragraph.
    laid: Option<Paragraph>,
    /// Where the text starts from the column's left edge.
    offset: f64,
    width: f64,
    empty_height: f64,
    before: f64,
    after: f64,
    /// The bullet and where it is from the column's left edge.
    bullet: Option<(Paragraph, f64)>,
    align: SlideAlign,
}

/// A body shaped, ready to be placed in columns of any height.
pub(super) struct Shapes {
    items: Vec<Shaped>,
    pub columns: Columns,
    /// The longest line: the length the lines need without wrapping, from
    /// the start of the text area.
    pub longest: f64,
    top: f64,
}

/// The paragraphs placed: the boxes to draw (bullets and text), where each
/// paragraph is, and how far down the lowest column goes.
pub(super) struct Placed {
    pub out: Vec<(f64, f64, Paragraph)>,
    pub paras: Vec<LaidPara>,
    pub used: f64,
}

/// Shape the paragraphs of a body.
pub(super) fn shape(shaper: &mut Shaper, layout: &Layout<'_>) -> Shapes {
    let body = layout.body;
    let px_per_emu = layout.px_per_emu;
    let [left, top, right, _] = layout.insets;
    let width = layout.width - left - right;
    let mut count = if layout.wrap {
        body.columns.clamp(1, MAX_COLUMNS) as usize
    } else {
        1
    };
    let gap = (body.column_spacing.max(0) as f64 * px_per_emu).min(width.max(0.0));
    while count > 1 && (width - gap * (count - 1) as f64) / (count as f64) < 1.0 {
        count -= 1;
    }
    let column_width = if count > 1 {
        (width - gap * (count - 1) as f64) / count as f64
    } else {
        width
    };
    let columns = Columns {
        count,
        width: column_width,
        gap: if count > 1 { gap } else { 0.0 },
        rtl: body.column_rtl && count > 1,
        left,
    };
    let one_point = EMU_PER_POINT * px_per_emu;
    let points_to_px = one_point * f64::from(body.font_scale);
    let reduction = f64::from(body.line_reduction);
    let mut items = Vec::with_capacity(body.paragraphs.len());
    let mut longest: f64 = 0.0;
    for (n, paragraph) in body.paragraphs.iter().enumerate() {
        let margin = paragraph.margin as f64 * px_per_emu;
        let indent = paragraph.indent as f64 * px_per_emu;
        let pieces = runs::pieces(paragraph, points_to_px, body.link_color);
        let text = pieces.text.clone();
        let size = (f64::from(paragraph.size()) * points_to_px) as f32;
        // Space before the first paragraph is not kept, as in PowerPoint.
        let text_points = paragraph.size() * body.font_scale;
        let spaced = |space: aster_slides::ParaSpace| {
            f64::from(space.points(text_points)) * one_point * (1.0 - reduction)
        };
        let before = if n > 0 {
            spaced(paragraph.space_before)
        } else {
            0.0
        };
        let after = spaced(paragraph.space_after);
        let (rule, factor, empty_line) = line_rule(
            paragraph.line_spacing,
            reduction,
            one_point,
            f64::from(size),
        );
        if text.is_empty() {
            // An empty line still takes its height.
            let offset = (margin + indent.min(0.0)).max(0.0).max(margin);
            items.push(Shaped {
                index: n,
                laid: None,
                offset,
                width: (column_width - offset).max(1.0),
                empty_height: empty_line,
                before,
                after,
                bullet: None,
                align: paragraph.align,
            });
            continue;
        }
        let spans = pieces.spans;
        let base = spans
            .first()
            .map(|span| span.style.clone())
            .unwrap_or_else(|| style(size, false, false, false));
        let language = aster_text::segment::guess_language(&text, DEFAULT_LANGUAGE);
        // The bullet hangs in the indent; text starts after it when the
        // bullet is wider than the indent leaves room for.
        let mut margin = margin;
        let mut bullet_mark = None;
        if let Some(bullet) = &paragraph.bullet {
            let first_size = paragraph
                .runs
                .first()
                .map_or(size, |run| (f64::from(run.size) * points_to_px) as f32);
            let (bullet, mark_style) = runs::bullet_mark(
                paragraph,
                bullet,
                paragraph.runs.first(),
                first_size,
                points_to_px,
            );
            let mark = shaper.lay_out(&Spec {
                text: &bullet,
                base: mark_style,
                spans: &[],
                language,
                width: None,
                scale: 1.0,
                line_height: LINE_HEIGHT,
                align: Align::Start,
                rules: Rules::for_language(language),
            });
            let bullet_x = (margin + indent).max(0.0);
            let after_mark = bullet_x + f64::from(mark.width()) + f64::from(first_size) * 0.3;
            margin = margin.max(after_mark);
            bullet_mark = Some((mark, bullet_x));
        }
        let text_width = (column_width - margin).max(1.0);
        let align = match paragraph.align {
            SlideAlign::Left | SlideAlign::Justify => Align::Start,
            SlideAlign::Center => Align::Center,
            SlideAlign::Right => Align::End,
        };
        // Sizes in `Style` are logical; the layout here is already in
        // physical pixels, so scale is 1.
        let spec = Spec {
            text: &text,
            base,
            spans: &spans,
            language,
            width: layout.wrap.then_some(text_width as f32),
            scale: 1.0,
            line_height: factor,
            align,
            rules: Rules::for_language(language),
        };
        let mut spacing = pieces.spacing;
        if layout.direction.is_stacked() {
            spacing = stacked_spacing(
                shaper,
                &spec,
                rule,
                &pieces.decor,
                &spacing,
                &pieces.shading,
            );
        }
        let laid = shaper.lay_out_with(
            &spec,
            &Extra {
                line: rule,
                decor: &pieces.decor,
                spacing: &spacing,
                shading: &pieces.shading,
                ..Extra::default()
            },
        );
        longest = longest.max(margin + f64::from(laid.width()));
        items.push(Shaped {
            index: n,
            laid: Some(laid),
            offset: margin,
            width: text_width,
            empty_height: 0.0,
            before,
            after,
            bullet: bullet_mark,
            align: paragraph.align,
        });
    }
    Shapes {
        items,
        columns,
        longest,
        top,
    }
}

/// The letter spacing that makes every character of a stacked paragraph at
/// least as long as its font size: the room each takes is measured on the
/// text laid out in one line, and what is missing is added after it. The
/// existing spacing of the paragraph is kept.
fn stacked_spacing(
    shaper: &mut Shaper,
    spec: &Spec<'_>,
    rule: aster_text::LineRule,
    decor: &[aster_text::Decor],
    spacing: &[Spacing],
    shading: &[aster_text::Shade],
) -> Vec<Spacing> {
    let probe = shaper.lay_out_with(
        &Spec {
            width: None,
            ..spec.clone()
        },
        &Extra {
            line: rule,
            decor,
            spacing,
            shading,
            ..Extra::default()
        },
    );
    let mut out = Vec::new();
    for (start, c) in spec.text.char_indices() {
        if c == '\n' || c == '\u{b}' {
            continue;
        }
        let end = start + c.len_utf8();
        let advance = probe
            .rects(start..end)
            .first()
            .map_or(0.0, |rect| rect[2] - rect[0]);
        let em = spec
            .spans
            .iter()
            .find(|span| span.range.contains(&start))
            .map_or(spec.base.size, |span| span.style.size);
        let own: f32 = spacing
            .iter()
            .filter(|s| s.range.contains(&start))
            .map(|s| s.amount)
            .sum();
        let amount = own + (em - advance).max(0.0);
        if amount != 0.0 {
            out.push(Spacing {
                range: start..end,
                amount,
            });
        }
    }
    out
}

/// Place shaped paragraphs in the columns, flowing down each to `limit`
/// pixels (from the top of the text area) before going on in the next.
pub(super) fn place(shapes: &Shapes, limit: f64) -> Placed {
    let columns = shapes.columns;
    let top = shapes.top;
    let mut out: Vec<(f64, f64, Paragraph)> = Vec::new();
    let mut paras: Vec<LaidPara> = Vec::new();
    let mut column = 0usize;
    let mut y = 0.0;
    let mut used: f64 = 0.0;
    // The space the paragraph before asks for after it.
    let mut after = 0.0;
    let last_column = columns.count.saturating_sub(1);
    let fits = |bottom: f64| bottom <= limit + 0.5;
    for (n, item) in shapes.items.iter().enumerate() {
        if n > 0 {
            y += after + item.before;
        }
        after = item.after;
        let piece = |column: usize, y: f64, height: f64, laid: Option<Paragraph>| LaidPara {
            x: columns.left_of(column) + item.offset,
            y: top + y,
            width: item.width,
            height,
            align: item.align,
            laid,
            index: item.index,
            column,
            col_x: columns.left_of(column),
            col_width: columns.width,
        };
        let Some(laid) = &item.laid else {
            // An empty paragraph: a line's height of nothing.
            if columns.count > 1 && y > 0.0 && column < last_column && !fits(y + item.empty_height)
            {
                column += 1;
                y = 0.0;
            }
            paras.push(piece(column, y, item.empty_height, None));
            y += item.empty_height;
            used = used.max(y);
            continue;
        };
        let lines = laid.lines();
        let first_y = y;
        let mut first = true;
        let mut push_piece = |paras: &mut Vec<LaidPara>,
                              out: &mut Vec<(f64, f64, Paragraph)>,
                              column: usize,
                              at: f64,
                              range: std::ops::Range<usize>| {
            let whole = range.start == 0 && range.end == lines.len();
            let part = if whole {
                laid.clone()
            } else {
                laid.lines_view(range.clone())
            };
            let height = f64::from(part.height());
            if first {
                if let Some((mark, bullet_x)) = &item.bullet {
                    out.push((columns.left_of(column) + bullet_x, top + at, mark.clone()));
                }
                first = false;
            }
            out.push((
                columns.left_of(column) + item.offset,
                top + at,
                part.clone(),
            ));
            paras.push(piece(column, at, height, Some(part)));
            height
        };
        if columns.count <= 1 || lines.is_empty() {
            let height = push_piece(&mut paras, &mut out, column, y, 0..lines.len());
            y += height;
            used = used.max(y);
            continue;
        }
        let mut start = 0usize;
        let mut at = first_y;
        for (index, line) in lines.iter().enumerate() {
            let from_start = f64::from(line.top - lines[start].top);
            let bottom = at + from_start + f64::from(line.height);
            if !fits(bottom) && column < last_column && (index > start || at > 0.0) {
                if index > start {
                    let height = push_piece(&mut paras, &mut out, column, at, start..index);
                    used = used.max(at + height);
                }
                column += 1;
                at = 0.0;
                start = index;
            }
        }
        let height = push_piece(&mut paras, &mut out, column, at, start..lines.len());
        y = at + height;
        used = used.max(y);
    }
    Placed { out, paras, used }
}

/// Lay out a body in its rectangle: shape it and place it in columns that
/// are as high as the rectangle less its insets.
pub(super) fn lay_out(shaper: &mut Shaper, layout: &Layout<'_>) -> Placed {
    let shapes = shape(shaper, layout);
    let limit = if shapes.columns.count > 1 {
        (layout.height - layout.insets[1] - layout.insets[3]).max(1.0)
    } else {
        f64::INFINITY
    };
    place(&shapes, limit)
}

/// The least height of the text area (insets not counted) at which a body
/// fits its columns: what "resize shape to fit text" makes a shape as
/// high as. For one column that is the height of the text; for more, the
/// least height at which the last column does not run past it, so the
/// columns come out balanced to a line.
pub(super) fn fitting_height(shaper: &mut Shaper, layout: &Layout<'_>) -> f64 {
    let shapes = shape(shaper, layout);
    if shapes.columns.count <= 1 {
        return place(&shapes, f64::INFINITY).used;
    }
    // One column holds everything at this height; no column needs more
    // than the tallest line.
    let mut high = place(&shapes, f64::INFINITY).used;
    let mut low = shapes
        .items
        .iter()
        .flat_map(|item| match &item.laid {
            Some(laid) => laid
                .lines()
                .iter()
                .map(|line| f64::from(line.height))
                .collect::<Vec<_>>(),
            None => vec![item.empty_height],
        })
        .fold(0.0, f64::max);
    if low >= high {
        return high;
    }
    // Whether the text fits columns `limit` high: the last column does not
    // go past it.
    let fits = |limit: f64| place(&shapes, limit).used <= limit + 0.5;
    if fits(low) {
        return low;
    }
    for _ in 0..24 {
        if high - low < 0.25 {
            break;
        }
        let middle = (low + high) / 2.0;
        if fits(middle) {
            high = middle;
        } else {
            low = middle;
        }
    }
    high
}
