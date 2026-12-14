//! `set_text`: replacing the whole text of a shape (or of a table cell)
//! while keeping what stayed, and setting what the change names.

use aster_slides::edit::{LINE_BREAK, TextPos};
use aster_slides::link::{Link, LinkKind};
use aster_slides::{Align, List, Run, TextBody, UnderlineKind};

use super::view::parse_color;
use super::wire::{Align as WireAlign, ListType, ParaSet, SpanSet, Va};
use crate::error::{ApiError, ApiResult, Kind, reason};
use crate::text::units::utf16_len;

pub const MAX_PARAS: usize = 2_000;
pub const MAX_UNITS: usize = 100_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tok {
    Ch(char),
    Para,
}

fn bad_text(why: &str) -> ApiError {
    ApiError::invalid_op(reason::BAD_TEXT, why.to_owned())
}

/// The checks that need nothing of the presentation.
pub fn check(paras: &[ParaSet]) -> ApiResult<()> {
    if paras.is_empty() || paras.len() > MAX_PARAS {
        return Err(ApiError::params(format!(
            "a text is 1 to {MAX_PARAS} paragraphs"
        )));
    }
    let mut units = 0;
    for para in paras {
        if para.level.is_some_and(|l| l > 8) {
            return Err(ApiError::params("level is 0 to 8"));
        }
        for span in &para.spans {
            check_str(&span.t)?;
            units += utf16_len(&span.t);
            if span
                .size
                .is_some_and(|s| !s.is_finite() || !(1.0..=4000.0).contains(&s))
            {
                return Err(ApiError::params("a size is 1 to 4000 points"));
            }
            if let Some(color) = &span.color
                && parse_color(color).is_none()
            {
                return Err(ApiError::params("a color is #rrggbb or #rrggbbaa"));
            }
            if let Some(Some(color)) = &span.bg
                && parse_color(color).is_none()
            {
                return Err(ApiError::params("a color is #rrggbb or #rrggbbaa"));
            }
            if let Some(font) = &span.font
                && (font.trim().is_empty()
                    || font.len() > 200
                    || font.chars().any(char::is_control))
            {
                return Err(ApiError::params("a font name is 1 to 200 characters"));
            }
            if let Some(Some(link)) = &span.link {
                link_kind(link)?;
            }
        }
    }
    if units > MAX_UNITS {
        return Err(ApiError::new(
            Kind::TooLarge,
            "the text of a shape is at most 100,000 units",
        ));
    }
    Ok(())
}

/// No carriage return and no NUL.
pub fn check_str(text: &str) -> ApiResult<()> {
    if text.contains(['\r', '\0']) {
        return Err(bad_text("no \\r and no U+0000"));
    }
    Ok(())
}

fn link_kind(address: &str) -> ApiResult<LinkKind> {
    let lower = address.trim().to_ascii_lowercase();
    if !(lower.starts_with("http:") || lower.starts_with("https:") || lower.starts_with("mailto:"))
    {
        return Err(ApiError::invalid_op(
            reason::BAD_LINK,
            "a link is an http:, https: or mailto: address",
        ));
    }
    LinkKind::address(address).map_err(|_| {
        ApiError::invalid_op(reason::BAD_LINK, "that is not an address a link can take")
    })
}

fn old_tokens(body: &TextBody) -> Vec<Tok> {
    let mut out = Vec::new();
    for (i, paragraph) in body.paragraphs.iter().enumerate() {
        if i > 0 {
            out.push(Tok::Para);
        }
        out.extend(paragraph.text().chars().map(Tok::Ch));
    }
    out
}

fn new_tokens(paras: &[ParaSet]) -> Vec<Tok> {
    let mut out = Vec::new();
    for (i, para) in paras.iter().enumerate() {
        if i > 0 {
            out.push(Tok::Para);
        }
        for span in &para.spans {
            out.extend(span.t.chars().map(Tok::Ch));
        }
    }
    out
}

/// The place in `body` before the token `index`.
fn position(body: &TextBody, index: usize) -> TextPos {
    let mut at = 0;
    for (para, paragraph) in body.paragraphs.iter().enumerate() {
        let text = paragraph.text();
        let count = text.chars().count();
        if index <= at + count {
            let offset = text
                .char_indices()
                .nth(index - at)
                .map_or(text.len(), |(o, _)| o);
            return TextPos::new(para, offset);
        }
        at += count + 1;
    }
    body.end()
}

fn plain(tokens: &[Tok]) -> String {
    tokens
        .iter()
        .map(|t| match t {
            Tok::Ch('\n') => LINE_BREAK,
            Tok::Ch(c) => *c,
            Tok::Para => '\n',
        })
        .collect()
}

/// Make the text of `body` what `paras` say, keeping the runs and
/// paragraphs of the longest common start and end of the old and the new
/// text, and set the fields that are present.
pub fn set_text(body: &mut TextBody, paras: &[ParaSet]) -> ApiResult<()> {
    let old = old_tokens(body);
    let new = new_tokens(paras);
    let most = old.len().min(new.len());
    let prefix = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let suffix = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take_while(|(a, b)| a == b)
        .count()
        .min(most - prefix);
    let (old_to, new_to) = (old.len() - suffix, new.len() - suffix);
    if prefix < old_to {
        let (from, to) = (position(body, prefix), position(body, old_to));
        body.delete(from, to);
    }
    if prefix < new_to {
        let at = position(body, prefix);
        body.insert(at, &plain(&new[prefix..new_to]));
    }
    body.ensure_paragraph();
    if body.paragraphs.len() != paras.len() || old_tokens(body) != new {
        return Err(ApiError::internal("a text change did not make the text"));
    }
    let levels = body.level_looks();
    for (k, para) in paras.iter().enumerate() {
        let paragraph = &mut body.paragraphs[k];
        // Setting a level gives the paragraph that level's looks; the level it
        // already has must leave what it looks like alone.
        if let Some(level) = para.level
            && u8::try_from(level).ok() != Some(paragraph.level)
        {
            paragraph.set_level(level as u8, &levels);
        }
        if let Some(align) = para.align {
            paragraph.align = match align {
                WireAlign::Left => Align::Left,
                WireAlign::Center => Align::Center,
                WireAlign::Right => Align::Right,
                WireAlign::Justify => Align::Justify,
            };
        }
        if let Some(list) = para.list {
            let level = usize::from(paragraph.level.min(8));
            let level_list = levels[level].list.clone();
            match list {
                Some(kind) => {
                    paragraph.list = Some(match kind {
                        ListType::Number => List::Number("arabicPeriod".into(), 1),
                        ListType::Bullet => match level_list {
                            Some(list @ List::Char(_)) => list,
                            _ => List::Char("\u{2022}".into()),
                        },
                    });
                    if kind == ListType::Bullet && paragraph.bullet_look.font.is_none() {
                        paragraph.bullet_look.font = Some("Arial".into());
                    }
                    if paragraph.margin == 0 {
                        paragraph.margin = 342_900;
                        paragraph.indent = -342_900;
                    }
                }
                None => {
                    paragraph.list = None;
                    if paragraph.indent < 0 && levels[level].list.is_none() {
                        paragraph.margin = levels[level].margin;
                        paragraph.indent = levels[level].indent;
                    }
                }
            }
        }
    }
    body.renumber();
    for (k, para) in paras.iter().enumerate() {
        let mut offset = 0;
        for span in &para.spans {
            let len = span.t.len();
            if len > 0 && !is_plain(span) {
                let (start, end) = (TextPos::new(k, offset), TextPos::new(k, offset + len));
                let link = match &span.link {
                    Some(Some(address)) => Some(Some(link_kind(address)?)),
                    Some(None) => Some(None),
                    None => None,
                };
                body.format(start, end, |run| set_span(run, span, &link));
            }
            offset += len;
        }
    }
    body.renumber();
    Ok(())
}

fn is_plain(span: &SpanSet) -> bool {
    span.size.is_none()
        && span.b.is_none()
        && span.i.is_none()
        && span.u.is_none()
        && span.s.is_none()
        && span.va.is_none()
        && span.color.is_none()
        && span.bg.is_none()
        && span.font.is_none()
        && span.link.is_none()
}

fn set_span(run: &mut Run, span: &SpanSet, link: &Option<Option<LinkKind>>) {
    if let Some(size) = span.size {
        run.size = size as f32;
    }
    if let Some(b) = span.b {
        run.bold = b;
    }
    if let Some(i) = span.i {
        run.italic = i;
    }
    if let Some(u) = span.u {
        run.underline = u;
        run.underline_kind = UnderlineKind::Single;
    }
    if let Some(s) = span.s {
        run.strike = s;
        run.strike_double = false;
    }
    if let Some(va) = &span.va {
        run.baseline = match va {
            Some(Va::Sup) => 30.0,
            Some(Va::Sub) => -25.0,
            None => 0.0,
        };
    }
    if let Some(color) = &span.color {
        run.color = parse_color(color);
    }
    if let Some(bg) = &span.bg {
        run.highlight = bg.as_deref().and_then(parse_color);
    }
    if let Some(font) = &span.font {
        let name = font.trim().to_owned();
        run.font = Some(name.clone());
        run.east_asian_font = Some(name);
    }
    if let Some(link) = link {
        run.link = link.clone().map(Link::new);
    }
}
