//! `docProps/app.xml`: the counts and slide titles a presentation's
//! extended properties keep.
//!
//! Written when slides were added, removed, moved, hidden or retitled, or
//! notes were added or taken away; otherwise the part keeps its bytes.
//! What is changed: `Slides`, `Notes` and `HiddenSlides`, and the slide
//! titles at the end of `TitlesOfParts` with the count of the last pair of
//! `HeadingPairs` (the pairs name their groups in the language of the
//! program that wrote the file, so the groups are told apart by position:
//! slide titles are the last). `Words`, `Paragraphs` and the rest stay.
//! When the part is not what is expected (the slide count it gives is not
//! the number of slides the file had, the pairs do not add up to the titles
//! listed) the part that does not fit is left alone rather than guessed at.
//!
//! `docProps/core.xml` is never touched: none of the savers of this
//! program change the modification time of a file.

use aster_slides::{Presentation, Role, Shape, Slide};

use crate::error::Result;
use crate::xml_edit::{children, escape, find_all, inner, qualified_name, set_attribute, text_of};

use super::{Parts, text_changed};

const PART: &str = "docProps/app.xml";

/// The title of a slide with none.
const UNTITLED: &str = "PowerPoint Presentation";

/// What the saver found about one slide of the output.
pub(super) struct Fact {
    /// Its place in the list the file had, when it is a slide of the file.
    pub old: Option<usize>,
    /// Hidden or shown since the file was read.
    pub hidden_changed: bool,
    /// Notes added or taken away.
    pub notes_flipped: bool,
}

/// The shape [`Slide::title`] takes the title from.
fn title_shape(slide: &Slide) -> Option<&Shape> {
    let own = || slide.shapes.iter().filter(|s| !s.inherited);
    own()
        .find(|s| s.role == Role::Title)
        .or_else(|| own().find(|s| s.text.as_ref().is_some_and(|t| !t.is_blank())))
}

/// Whether the text the slide's title comes from was edited.
fn retitled(slide: &Slide) -> bool {
    match title_shape(slide) {
        Some(shape) => match &shape.source {
            Some(source) => text_changed(shape, source),
            None => true,
        },
        None => false,
    }
}

fn number(xml: &str, name: &str) -> Option<usize> {
    let span = find_all(xml, name).into_iter().next()?;
    let element = &xml[span.start..span.end];
    let (open, close) = inner(element);
    element[open..close].trim().parse().ok()
}

/// An edit of the part: the range it replaces and what goes there.
type Edit = (usize, usize, String);

fn set_number(xml: &str, name: &str, value: usize, edits: &mut Vec<Edit>) {
    if let Some(span) = find_all(xml, name).into_iter().next() {
        let element = &xml[span.start..span.end];
        let (open, close) = inner(element);
        if open != close || !element.ends_with("/>") {
            edits.push((span.start + open, span.start + close, value.to_string()));
        }
    }
}

/// Bring the part up to date with the slides written. `old_count` is the
/// number of slides the file listed.
pub(super) fn update(
    parts: &mut Parts,
    presentation: &Presentation,
    facts: &[Fact],
    old_count: usize,
) -> Result<()> {
    let slides = &presentation.slides;
    let changed = facts.len() != old_count
        || facts
            .iter()
            .enumerate()
            .any(|(i, f)| f.old != Some(i) || f.hidden_changed || f.notes_flipped)
        || slides
            .iter()
            .zip(facts)
            .any(|(slide, f)| f.old.is_some() && retitled(slide));
    if !changed || !parts.has(PART) {
        return Ok(());
    }
    let (bom, xml) = text_of(&parts.get(PART)?);
    if number(&xml, "Slides") != Some(old_count) {
        return Ok(());
    }
    let mut edits: Vec<Edit> = Vec::new();
    set_number(&xml, "Slides", slides.len(), &mut edits);
    if number(&xml, "Notes").is_some() {
        let notes = slides.iter().filter(|s| s.notes.is_some()).count();
        set_number(&xml, "Notes", notes, &mut edits);
    }
    if number(&xml, "HiddenSlides").is_some() {
        let hidden = slides.iter().filter(|s| s.hidden).count();
        set_number(&xml, "HiddenSlides", hidden, &mut edits);
    }
    titles(&xml, presentation, facts, old_count, &mut edits);
    edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut out = xml.clone();
    for (start, end, new) in edits {
        out.replace_range(start..end, &new);
    }
    if out != xml {
        parts.put(PART, [bom.as_slice(), out.as_bytes()].concat());
    }
    Ok(())
}

/// The slide titles: the last group of `TitlesOfParts`, and the last pair
/// of `HeadingPairs` that counts them.
fn titles(
    xml: &str,
    presentation: &Presentation,
    facts: &[Fact],
    old_count: usize,
    edits: &mut Vec<Edit>,
) {
    let (Some(pairs), Some(titles)) = (
        find_all(xml, "HeadingPairs").into_iter().next(),
        find_all(xml, "TitlesOfParts").into_iter().next(),
    ) else {
        return;
    };
    // The counts of the pairs.
    let pairs_text = &xml[pairs.start..pairs.end];
    let counts: Vec<(usize, usize, usize)> = find_all(pairs_text, "i4")
        .into_iter()
        .filter_map(|span| {
            let element = &pairs_text[span.start..span.end];
            let (open, close) = inner(element);
            let value = element[open..close].trim().parse().ok()?;
            Some((
                pairs.start + span.start + open,
                pairs.start + span.start + close,
                value,
            ))
        })
        .collect();
    let Some(&(last_start, last_end, last)) = counts.last() else {
        return;
    };
    let total: usize = counts.iter().map(|c| c.2).sum();
    if last != old_count {
        return;
    }
    // The titles listed.
    let titles_text = &xml[titles.start..titles.end];
    let Some(vector) = find_all(titles_text, "vector").into_iter().next() else {
        return;
    };
    let vector_text = &titles_text[vector.start..vector.end];
    let entries: Vec<_> = children(vector_text)
        .into_iter()
        .filter(|s| s.name == "lpstr")
        .collect();
    if entries.len() != total || old_count == 0 {
        return;
    }
    let (open, close) = inner(vector_text);
    let tag = qualified_name(&vector_text[entries[0].start..entries[0].end]).to_owned();
    let mut new = String::new();
    for entry in &entries[..total - old_count] {
        new.push_str(&vector_text[entry.start..entry.end]);
    }
    let first = total - old_count;
    for (slide, fact) in presentation.slides.iter().zip(facts) {
        match fact.old {
            // As the file has it unless the title was edited.
            Some(old) if !retitled(slide) => {
                let entry = &entries[first + old];
                new.push_str(&vector_text[entry.start..entry.end]);
            }
            _ => {
                let title = slide.title().unwrap_or_else(|| UNTITLED.to_owned());
                new.push_str(&format!("<{tag}>{}</{tag}>", escape(&title)));
            }
        }
    }
    let size = total - old_count + presentation.slides.len();
    let head = set_attribute(&vector_text[..open], "size", &size.to_string());
    let base = titles.start + vector.start;
    edits.push((
        base,
        base + vector_text.len(),
        format!("{head}{new}{}", &vector_text[close..]),
    ));
    edits.push((last_start, last_end, presentation.slides.len().to_string()));
}
