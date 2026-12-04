//! How the runs and the bullet of a paragraph are handed to the text
//! layout: capitals, kinds of underline and strikethrough, character
//! spacing and highlights, and the bullet's own colour, size and typeface.

use aster_slides::{BulletSize, Caps, Paragraph, Rgba, Run, UnderlineKind};
use aster_text::{Decor, Family, Shade, Spacing, Span, Stroke, Style as TextStyle};

use super::{PAGE_TEXT, run_style, style};

/// Small capitals are drawn at this share of the size.
const SMALL_CAPS: f32 = 0.8;

/// What the layout of a paragraph is given besides its text: the spans of
/// its runs, and the ranges that need more than a span says.
#[derive(Default)]
pub(super) struct Pieces {
    /// The text as drawn (capitals applied).
    pub text: String,
    pub spans: Vec<Span>,
    pub decor: Vec<Decor>,
    pub spacing: Vec<Spacing>,
    pub shading: Vec<Shade>,
}

/// A character in capitals when that does not change its length in bytes
/// (so that offsets in the drawn text are those of the text).
fn capital(c: char) -> char {
    let mut upper = c.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(u), None) if u.len_utf8() == c.len_utf8() => u,
        _ => c,
    }
}

fn stroke_of(kind: UnderlineKind) -> Stroke {
    match kind {
        UnderlineKind::Single => Stroke::Single,
        UnderlineKind::Double => Stroke::Double,
        UnderlineKind::Thick => Stroke::Thick,
        UnderlineKind::Dotted => Stroke::Dotted,
        UnderlineKind::Dashed => Stroke::Dashed,
        UnderlineKind::Wavy => Stroke::Wave,
    }
}

/// The spans and the rest for the runs of `paragraph`; sizes are scaled
/// by `points_to_px`. Linked text is underlined and drawn in `link_color`
/// (the theme's hyperlink colour), unless the link keeps the text's own.
pub(super) fn pieces(paragraph: &Paragraph, points_to_px: f64, link_color: Rgba) -> Pieces {
    let mut out = Pieces::default();
    let mut start = 0;
    for run in &paragraph.runs {
        let size = (f64::from(run.size) * points_to_px) as f32;
        let mut base = run_style(run, size);
        if let Some(link) = &run.link {
            base.underline = true;
            if !link.own_color {
                base.color = link_color;
            }
        }
        let text_start = out.text.len();
        match run.caps {
            Caps::None => out.text.push_str(&run.text),
            Caps::All => out.text.extend(run.text.chars().map(capital)),
            Caps::Small => {
                // Runs of lower case letters, drawn as capitals of a
                // smaller size, and the rest.
                let mut piece_start = out.text.len();
                let mut small: Option<bool> = None;
                for c in run.text.chars() {
                    let lower = c.is_lowercase() && capital(c) != c;
                    if small.is_some_and(|s| s != lower) {
                        let range = piece_start..out.text.len();
                        out.spans
                            .push(small_span(range, &base, small == Some(true)));
                        piece_start = out.text.len();
                    }
                    small = Some(lower);
                    out.text.push(if lower { capital(c) } else { c });
                }
                if let Some(s) = small {
                    let range = piece_start..out.text.len();
                    out.spans.push(small_span(range, &base, s));
                }
            }
        }
        let range = text_start..out.text.len();
        if run.caps != Caps::Small {
            out.spans.push(Span {
                range: range.clone(),
                style: base,
            });
        }
        let end = start + run.text.len();
        debug_assert_eq!(out.text.len(), end);
        let (long_underline, double_strike) = (
            run.underline && run.underline_kind != UnderlineKind::Single,
            run.strike && run.strike_double,
        );
        if (long_underline || double_strike) && !range.is_empty() {
            out.decor.push(Decor {
                range: range.clone(),
                underline: if long_underline {
                    stroke_of(run.underline_kind)
                } else {
                    Stroke::None
                },
                words_only: false,
                strike: if double_strike {
                    Stroke::Double
                } else {
                    Stroke::None
                },
                color: None,
            });
        }
        if run.spacing != 0.0 && !range.is_empty() {
            out.spacing.push(Spacing {
                range: range.clone(),
                amount: (f64::from(run.spacing) * points_to_px) as f32,
            });
        }
        if let Some(color) = run.highlight
            && !range.is_empty()
        {
            out.shading.push(Shade { range, color });
        }
        start = end;
    }
    out
}

fn small_span(range: std::ops::Range<usize>, base: &TextStyle, small: bool) -> Span {
    let mut style = base.clone();
    if small {
        style.size = (style.size * SMALL_CAPS).max(0.5);
    }
    Span { range, style }
}

/// The mark of a bullet or number, and how it is drawn: `first` is the
/// first run of the paragraph (the text the bullet stands before) and
/// `size` its size in pixels.
pub(super) fn bullet_mark(
    paragraph: &Paragraph,
    bullet: &str,
    first: Option<&Run>,
    size: f32,
    points_to_px: f64,
) -> (String, TextStyle) {
    let look = &paragraph.bullet_look;
    let px = match look.size {
        BulletSize::Text => size,
        BulletSize::Percent(share) => size * share.clamp(0.25, 4.0),
        BulletSize::Points(points) => (f64::from(points.clamp(1.0, 4_000.0)) * points_to_px) as f32,
    };
    let (mark, family) = match look.font.as_deref() {
        Some(font) => match symbol_font_mark(font, bullet) {
            Some(mark) => (mark, None),
            None => (bullet.to_owned(), Some(font)),
        },
        None => (bullet.to_owned(), None),
    };
    let mut mark_style = style(px, false, false, false);
    mark_style.color = look
        .color
        .or_else(|| first.and_then(|run| run.color))
        .unwrap_or(PAGE_TEXT);
    if let Some(font) = family {
        let name: String = font
            .chars()
            .filter(|c| !matches!(c, '"' | ',' | ';'))
            .collect();
        if !name.trim().is_empty() {
            mark_style.family = Family::List(format!("\"{}\", system-ui", name.trim()).into());
        }
    }
    (mark, mark_style)
}

/// A bullet written in a symbol font (Wingdings, Symbol ...), whose
/// characters are not the letters they look like, as the character that
/// stands for it in Unicode. Only the usual bullets are known; others are
/// drawn as the character the file has.
fn symbol_font_mark(font: &str, bullet: &str) -> Option<String> {
    let lower = font.to_lowercase();
    let c = bullet.chars().next()?;
    let mapped = if lower == "wingdings" {
        match c {
            '\u{A7}' => '\u{25AA}',
            '\u{D8}' => '\u{27A2}',
            '\u{FC}' => '\u{2713}',
            '\u{FE}' => '\u{2611}',
            '\u{E8}' | '\u{E0}' => '\u{2794}',
            '\u{A8}' => '\u{25FB}',
            'v' => '\u{2756}',
            'l' => '\u{25CF}',
            'n' => '\u{25A0}',
            'q' => '\u{2751}',
            'o' => '\u{25A1}',
            'u' => '\u{25C6}',
            'p' => '\u{25A3}',
            _ => return None,
        }
    } else if lower == "symbol" {
        match c {
            '\u{B7}' => '\u{2022}',
            '\u{A8}' => '\u{2666}',
            _ => return None,
        }
    } else if lower.starts_with("wingdings") {
        '\u{25CF}'
    } else {
        return None;
    };
    Some(mapped.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use aster_slides::{BulletLook, Run};

    fn paragraph(runs: Vec<Run>) -> Paragraph {
        Paragraph {
            runs,
            ..Paragraph::default()
        }
    }

    #[test]
    fn capitals_keep_the_length_of_the_text() {
        let mut run = Run::new("abc ß é", 18.0);
        run.caps = Caps::All;
        let out = pieces(&paragraph(vec![run]), 1.0, [0, 0, 0, 255]);
        assert_eq!(out.text, "ABC ß É");
        assert_eq!(out.spans.len(), 1);
    }

    #[test]
    fn small_capitals_make_pieces_of_two_sizes() {
        let mut run = Run::new("Ab cD", 20.0);
        run.caps = Caps::Small;
        let out = pieces(&paragraph(vec![run]), 1.0, [0, 0, 0, 255]);
        assert_eq!(out.text, "AB CD");
        let sizes: Vec<(std::ops::Range<usize>, f32)> = out
            .spans
            .iter()
            .map(|s| (s.range.clone(), s.style.size))
            .collect();
        assert_eq!(
            sizes,
            vec![
                (0..1, 20.0),
                (1..2, 16.0),
                (2..3, 20.0),
                (3..4, 16.0),
                (4..5, 20.0)
            ]
        );
    }

    #[test]
    fn a_bullet_takes_its_own_colour_size_and_symbol() {
        let mut p = paragraph(vec![Run::new("x", 20.0)]);
        p.bullet_look = BulletLook {
            color: Some([1, 2, 3, 255]),
            size: BulletSize::Percent(0.5),
            font: Some("Wingdings".into()),
        };
        let (mark, style) = bullet_mark(&p, "\u{A7}", p.runs.first(), 20.0, 1.0);
        assert_eq!(mark, "\u{25AA}");
        assert_eq!(style.color, [1, 2, 3, 255]);
        assert_eq!(style.size, 10.0);
    }
}
