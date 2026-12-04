//! The date, footer and slide number of a slide.
//!
//! They are placeholders (`dt`, `ftr`, `sldNum`) a slide has or has not. A
//! layout keeps its own three in [`Layout::footers`], resolved: where they
//! stand, how their text looks and what it says. [`apply`] adds, changes
//! and removes the slide's from [`FooterOptions`] the way PowerPoint's
//! "Header and Footer" dialog does; [`options_of`] reads the options back.
//!
//! A new placeholder takes its frame, text look and (for the slide number
//! and an automatic date) its field from the layout's, and is written as a
//! placeholder that inherits its frame.

use std::sync::Arc;

use crate::fields::{self, Date, FieldKind};
use crate::{Layout, Paragraph, Role, Shape, Slide, TextBody, default_levels};

/// The three placeholders, by `p:ph` type.
pub const KINDS: [&str; 3] = ["dt", "ftr", "sldNum"];

/// What a layout's (or master's) `hf` element lets show; all of them when
/// it has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeaderFooter {
    pub date: bool,
    pub footer: bool,
    pub number: bool,
}

impl Default for HeaderFooter {
    fn default() -> Self {
        Self {
            date: true,
            footer: true,
            number: true,
        }
    }
}

/// The date placeholder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum DateOption {
    /// None.
    #[default]
    None,
    /// A field that shows today's date in PowerPoint's format 1 to 13
    /// (`datetime1` ...).
    Auto(u8),
    /// A text typed in.
    Fixed(String),
}

/// The options of the header and footer dialog.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FooterOptions {
    pub date: DateOption,
    /// The footer's text; `None` for no footer placeholder.
    pub footer: Option<String>,
    /// Whether the slide number shows.
    pub number: bool,
    /// "Don't show on title slide": slides on a title layout are left alone
    /// and the presentation says so (`showSpecialPlsOnTitleSld="0"`).
    pub skip_title_slide: bool,
}

/// Which slides the options are applied to: the current one, the ones
/// selected in the strip, or all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FooterScope {
    Current,
    Selected,
    All,
}

/// What applying options did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FooterOutcome {
    /// Slides that changed.
    pub slides: usize,
    /// Placeholders that could not be added because the slide's layout has
    /// none of that kind.
    pub missing: usize,
    /// Slides on a title layout left alone.
    pub title_slides: usize,
}

/// A date, footer or slide number placeholder of a slide itself.
pub fn is_footer(shape: &Shape) -> bool {
    !shape.inherited
        && shape
            .placeholder
            .as_ref()
            .is_some_and(|p| KINDS.contains(&p.kind.as_str()))
}

fn kind_of(shape: &Shape) -> Option<&str> {
    shape
        .placeholder
        .as_ref()
        .map(|p| p.kind.as_str())
        .filter(|k| KINDS.contains(k))
}

/// Whether the layout is a title layout: it says `type="title"`, or has a
/// centred title placeholder.
pub fn is_title_layout(layout: &Layout) -> bool {
    match layout.kind.as_deref() {
        Some(kind) => kind == "title",
        None => layout
            .slide
            .shapes
            .iter()
            .any(|s| s.placeholder.as_ref().is_some_and(|p| p.kind == "ctrTitle")),
    }
}

/// The options as the slide has them.
pub fn options_of(slide: &Slide, show_special_on_title: bool) -> FooterOptions {
    let find = |kind: &str| {
        slide
            .shapes
            .iter()
            .find(|s| !s.inherited && kind_of(s) == Some(kind))
    };
    let date = match find("dt") {
        None => DateOption::None,
        Some(shape) => {
            let field = shape
                .text
                .iter()
                .flat_map(|b| &b.paragraphs)
                .flat_map(|p| &p.runs)
                .find_map(fields::field_of);
            match field {
                Some(FieldKind::DateTime(n)) => DateOption::Auto(n),
                _ => DateOption::Fixed(
                    shape
                        .text
                        .as_ref()
                        .map(TextBody::plain_text)
                        .unwrap_or_default(),
                ),
            }
        }
    };
    FooterOptions {
        date,
        footer: find("ftr").map(|s| {
            s.text
                .as_ref()
                .map(TextBody::plain_text)
                .unwrap_or_default()
        }),
        number: find("sldNum").is_some(),
        skip_title_slide: !show_special_on_title,
    }
}

/// What applying the options to one slide did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Applied {
    pub changed: bool,
    pub missing: usize,
    /// The slide is on a title layout and was left alone.
    pub skipped_title: bool,
}

/// Put `options` on `slide`, which is slide number `number` and on `layout`.
/// `seed` makes the ids of new fields; it is advanced.
pub fn apply(
    slide: &mut Slide,
    layout: Option<&Layout>,
    options: &FooterOptions,
    number: u32,
    today: Date,
    seed: &mut u64,
) -> Applied {
    let mut out = Applied::default();
    if options.skip_title_slide && layout.is_some_and(is_title_layout) {
        out.skipped_title = true;
        return out;
    }
    let wanted = |kind: &str| -> Option<Vec<Piece>> {
        match kind {
            "dt" => match &options.date {
                DateOption::None => None,
                DateOption::Auto(n) => Some(vec![Piece::Field(
                    format!("datetime{}", (*n).clamp(1, 13)),
                    fields::english_date(*n, today),
                )]),
                DateOption::Fixed(text) => Some(vec![Piece::Text(text.clone())]),
            },
            "ftr" => options
                .footer
                .as_ref()
                .map(|text| vec![Piece::Text(text.clone())]),
            _ => options
                .number
                .then(|| vec![Piece::Field("slidenum".to_owned(), number.to_string())]),
        }
    };
    for kind in KINDS {
        let existing: Vec<usize> = slide
            .shapes
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.inherited && kind_of(s) == Some(kind))
            .map(|(i, _)| i)
            .collect();
        match wanted(kind) {
            None => {
                for &i in existing.iter().rev() {
                    slide.shapes.remove(i);
                    out.changed = true;
                }
            }
            Some(pieces) => match existing.first() {
                Some(&i) => {
                    if !shows(&slide.shapes[i], &pieces) {
                        set_pieces(&mut slide.shapes[i], &pieces, seed);
                        out.changed = true;
                    }
                }
                None => {
                    let Some(template) =
                        layout.and_then(|l| l.footers.iter().find(|f| kind_of(f) == Some(kind)))
                    else {
                        out.missing += 1;
                        continue;
                    };
                    let mut shape = template.clone();
                    shape.source = None;
                    shape.inherited = false;
                    shape.role = Role::Footer;
                    set_pieces(&mut shape, &pieces, seed);
                    slide.shapes.push(shape);
                    out.changed = true;
                }
            },
        }
    }
    out
}

/// What goes in a placeholder: text, or a field of a type with the text it
/// caches.
enum Piece {
    Text(String),
    Field(String, String),
}

/// Whether the shape already says it (a field of that type, or that text).
fn shows(shape: &Shape, pieces: &[Piece]) -> bool {
    let Some(body) = &shape.text else {
        return false;
    };
    let [paragraph] = body.paragraphs.as_slice() else {
        return false;
    };
    match pieces {
        [Piece::Text(text)] => {
            paragraph.runs.iter().all(|r| fields::field_of(r).is_none())
                && paragraph.text() == *text
        }
        [Piece::Field(kind, _)] => {
            let want = if kind == "slidenum" {
                FieldKind::SlideNumber
            } else {
                kind.strip_prefix("datetime")
                    .and_then(|n| n.parse().ok())
                    .map_or(FieldKind::Other, FieldKind::DateTime)
            };
            matches!(paragraph.runs.as_slice(), [run] if fields::field_of(run) == Some(want))
        }
        _ => false,
    }
}

fn set_pieces(shape: &mut Shape, pieces: &[Piece], seed: &mut u64) {
    let mut body = shape.text.take().unwrap_or_default();
    let levels = body
        .levels
        .clone()
        .unwrap_or_else(|| Arc::new(default_levels()));
    let mut paragraph = Paragraph::new_at(0, &levels);
    let base = paragraph.end.clone();
    for piece in pieces {
        let run = match piece {
            Piece::Text(text) => crate::Run {
                text: text.clone(),
                source: None,
                ..base.clone()
            },
            Piece::Field(kind, text) => {
                *seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
                fields::new_field_run(kind, text, &base, &fields::guid(*seed))
            }
        };
        if !run.text.is_empty() {
            paragraph.runs.push(run);
        }
    }
    body.paragraphs = vec![paragraph];
    body.levels = Some(levels);
    shape.text = Some(body);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Frame, Geometry, Placeholder};

    fn placeholder(kind: &str, idx: u32, y: i64) -> Shape {
        let mut shape = Shape::new(Frame::new(0, y, 100, 50), Geometry::Rect, Role::Footer);
        shape.placeholder = Some(Placeholder {
            kind: kind.to_owned(),
            idx: Some(idx),
        });
        shape.text = Some(TextBody {
            paragraphs: vec![Paragraph::default()],
            levels: Some(Arc::new(default_levels())),
            ..TextBody::default()
        });
        shape
    }

    fn layout(kind: Option<&str>, with: &[&str]) -> Layout {
        Layout {
            name: "L".into(),
            part: "p".into(),
            slide: Slide::default(),
            kind: kind.map(str::to_owned),
            footers: with
                .iter()
                .enumerate()
                .map(|(i, k)| placeholder(k, 10 + i as u32, 500 + i as i64))
                .collect(),
            hf: HeaderFooter::default(),
        }
    }

    const TODAY: Date = Date {
        year: 2026,
        month: 12,
        day: 4,
    };

    #[test]
    fn options_add_change_and_remove_the_three_placeholders() {
        let layout = layout(Some("obj"), &["dt", "ftr", "sldNum"]);
        let mut slide = Slide::default();
        let mut seed = 1;
        let options = FooterOptions {
            date: DateOption::Auto(1),
            footer: Some("Confidential".into()),
            number: true,
            skip_title_slide: false,
        };
        let done = apply(&mut slide, Some(&layout), &options, 3, TODAY, &mut seed);
        assert!(done.changed);
        assert_eq!(slide.shapes.len(), 3);
        assert_eq!(slide.shapes[2].frame, Frame::new(0, 502, 100, 50));
        assert_eq!(options_of(&slide, true), options);
        // Applying the same again changes nothing.
        let again = apply(&mut slide, Some(&layout), &options, 3, TODAY, &mut seed);
        assert!(!again.changed);
        // A fixed date and no number.
        let options = FooterOptions {
            date: DateOption::Fixed("1 Jan".into()),
            footer: None,
            number: false,
            skip_title_slide: false,
        };
        assert!(apply(&mut slide, Some(&layout), &options, 3, TODAY, &mut seed).changed);
        assert_eq!(slide.shapes.len(), 1);
        assert_eq!(options_of(&slide, true), options);
    }

    #[test]
    fn a_layout_without_the_placeholder_is_counted_and_title_slides_can_be_skipped() {
        let no_number = layout(Some("obj"), &["dt", "ftr"]);
        let mut slide = Slide::default();
        let mut seed = 1;
        let options = FooterOptions {
            number: true,
            footer: Some("x".into()),
            ..Default::default()
        };
        let done = apply(&mut slide, Some(&no_number), &options, 1, TODAY, &mut seed);
        assert_eq!((done.missing, slide.shapes.len()), (1, 1));
        let title = layout(Some("title"), &["sldNum"]);
        let mut slide = Slide::default();
        let skip = FooterOptions {
            number: true,
            skip_title_slide: true,
            ..Default::default()
        };
        let done = apply(&mut slide, Some(&title), &skip, 1, TODAY, &mut seed);
        assert!(done.skipped_title && slide.shapes.is_empty());
        assert!(is_title_layout(&title));
    }
}
