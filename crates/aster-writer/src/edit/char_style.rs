//! Character styles: applying one to text, editing one, making one.
//!
//! **What a character style is here.** A [`crate::Style`] of kind
//! [`StyleKind::Character`] sets some run properties ([`Style::own_run`]);
//! its final look ([`Style::run`]) is the document defaults with what the
//! style and the styles it is based on set. A run names its character style
//! in [`Run::style`] (`w:rStyle`); the run's look is the paragraph's base
//! look with the fields the style sets on top, and then what the run sets
//! itself.
//!
//! **Applying.** [`apply_character_style`] gives the text of a range the
//! style (or with `None` takes the character style away: Word's "Default
//! Paragraph Font"). The runs are split at the ends of the range. What the
//! old style gave a run goes back to the paragraph's base, what the new one
//! sets is put on, and what the run set itself (a value that is neither the
//! old style's nor the base's) stays. A paragraph mark is not given a style.
//! In the window a caret applies it to the word around the caret (and to
//! nothing where the caret is in no word): a character style has no pending
//! form like the toolbar's bold.
//!
//! **Editing.** [`modify_character_style`] sets run properties on the
//! style; the styles based on it and every run that has the style (or one
//! based on it) follow where the run does not set the field itself, as for
//! paragraph styles. A paragraph style linked to the character style
//! (`w:link`) gets the same run properties; links are neither made nor
//! broken. [`add_character_style`] makes a style, [`update_character_style_from`]
//! is "update to match the selection".
//!
//! **Clear formatting** ([`super::clear_formatting`]) keeps the character
//! style, as it did before this module: only the direct formatting goes,
//! and "no character style" is the separate command here.
//!
//! None of this is recorded as a tracked change by itself; applying a style
//! is a change of the run's formatting, which `record::format` records
//! while tracking, as for bold. Editing a style is never recorded, as for
//! paragraph styles.

use std::sync::Arc;

use crate::{
    Document, ParaFields, ParaProps, Pos, Rgba, Run, RunFields, RunLook, Style, StyleEdit,
    StyleKind, StyleSheet, Underline,
};

use super::style::{
    MAX_STYLE_SIZE, MIN_STYLE_SIZE, StyleError, StyleField, StyleRef, check_parent, checked_name,
    follow_link, fresh_id, parent_choices, put_fields, record, restyle, set_parent,
};
use super::{ends, merge_runs, paths_between, split_run};

/// What a character style comes to: what the dialog shows.
#[derive(Clone, Debug, PartialEq)]
pub struct CharFormat {
    pub id: Arc<str>,
    pub name: String,
    pub based_on: Option<Arc<str>>,
    /// The character styles that may be chosen as the one this style is
    /// based on (not this style, none based on it; not hidden).
    pub based_on_choices: Vec<StyleRef>,
    /// The paragraph style whose run properties this style shares
    /// (`w:link`).
    pub linked: Option<StyleRef>,
    pub font: Option<Arc<str>>,
    pub east_asian_font: Option<Arc<str>>,
    /// Points.
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: Option<Underline>,
    pub strike: bool,
    /// `None` for automatic.
    pub color: Option<Rgba>,
    pub highlight: Option<Rgba>,
}

/// The fields to change in a character style: what is `Some` is set. The
/// size is points.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CharPatch {
    pub font: Option<Option<Arc<str>>>,
    pub east_asian_font: Option<Option<Arc<str>>>,
    pub size: Option<f32>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<Option<Underline>>,
    pub strike: Option<bool>,
    pub color: Option<Option<Rgba>>,
    pub highlight: Option<Option<Rgba>>,
    /// The style this one is based on: `Some(None)` for none; see
    /// [`StyleError`] for what is refused.
    pub based_on: Option<Option<Arc<str>>>,
}

fn patch_values(patch: &CharPatch) -> (RunFields, RunLook) {
    let mut rf = RunFields::NONE;
    let mut look = RunLook::default();
    macro_rules! run {
        ($($field:ident => $flag:ident),+) => {
            $( if let Some(v) = &patch.$field {
                rf.insert(RunFields::$flag);
                look.$field = v.clone();
            } )+
        };
    }
    run!(
        font => FONT,
        east_asian_font => EAST_ASIAN_FONT,
        size => SIZE,
        bold => BOLD,
        italic => ITALIC,
        underline => UNDERLINE,
        strike => STRIKE,
        color => COLOR,
        highlight => HIGHLIGHT
    );
    (rf, look)
}

fn character_style<'a>(sheet: &'a StyleSheet, id: &str) -> Result<&'a Style, StyleError> {
    let style = sheet.get(id).ok_or(StyleError::UnknownStyle)?;
    if style.kind != StyleKind::Character {
        return Err(StyleError::NotCharacterStyle);
    }
    Ok(style)
}

/// What the character style `id` comes to; `None` if there is no such
/// character style.
pub fn character_style_format(doc: &Document, id: &str) -> Option<CharFormat> {
    let style = character_style(&doc.styles, id).ok()?;
    Some(CharFormat {
        id: style.id.clone(),
        name: style.name.clone(),
        based_on: style.based_on.clone(),
        based_on_choices: parent_choices(&doc.styles, style),
        linked: doc.styles.linked(id).map(|s| StyleRef {
            id: s.id.clone(),
            name: s.name.clone(),
        }),
        font: style.run.font.clone(),
        east_asian_font: style.run.east_asian_font.clone(),
        size: style.run.size,
        bold: style.run.bold,
        italic: style.run.italic,
        underline: style.run.underline,
        strike: style.run.strike,
        color: style.run.color,
        highlight: style.run.highlight,
    })
}

/// The character style of the text from `from` to `to`: `Some(id)` when all
/// of its text has that style; `None` when the text has none, has different
/// ones. For a caret it is the style of the text the caret is in (at the
/// end of a run, of the run before).
pub fn character_style_at(doc: &Document, from: &Pos, to: &Pos) -> Option<Arc<str>> {
    let (f, t) = ends(doc, from, to)?;
    if f == t {
        return run_at(doc, &f)?.0.style.clone();
    }
    let mut found: Option<Option<Arc<str>>> = None;
    for path in paths_between(doc, &f.path, &t.path) {
        let p = doc.paragraph(&path)?;
        let a = if path == f.path { f.offset } else { 0 };
        let b = if path == t.path { t.offset } else { p.len() };
        let mut start = 0;
        for run in &p.runs {
            let end = start + run.text.len();
            if !run.text.is_empty() && start < b && end > a {
                match &found {
                    None => found = Some(run.style.clone()),
                    Some(s) if *s == run.style => {}
                    Some(_) => return None,
                }
            }
            start = end;
        }
    }
    found.flatten()
}

/// The look `look` has under character style `to` instead of `from`: what
/// `from` set (and the look still has) goes back to `base`, then what `to`
/// sets is put on wherever the look is at the base. What the run sets itself
/// stays.
fn restyled_look(
    sheet: &StyleSheet,
    look: &RunLook,
    from: Option<&str>,
    to: Option<&str>,
    base: &RunLook,
) -> RunLook {
    let mut out = look.clone();
    let fields = |id: Option<&str>| match id.and_then(|i| sheet.get(i)) {
        Some(s) if s.kind == StyleKind::Character => Some((
            s.own_run
                .union(RunFields::differing(&s.run, &sheet.default_run)),
            s.run.clone(),
        )),
        _ => None,
    };
    if let Some((set, run)) = fields(from) {
        let follows = set.without(RunFields::differing(&out, &run));
        RunFields::copy(follows, base, &mut out);
    }
    if let Some((set, run)) = fields(to) {
        let at_base = set.without(RunFields::differing(&out, base));
        RunFields::copy(at_base, &run, &mut out);
    }
    out
}

fn gives_style(run: &Run) -> bool {
    !run.text.is_empty() && !matches!(run.kind, crate::Inline::Marker)
}

/// Give the text from `from` to `to` the character style `id`, or with
/// `None` take its character style away (see the module documentation).
/// Returns whether anything changed; an error (nothing changed) for an id
/// that is no style or no character style.
pub fn apply_character_style(
    doc: &mut Document,
    from: &Pos,
    to: &Pos,
    id: Option<&str>,
) -> Result<bool, StyleError> {
    let wanted: Option<Arc<str>> = match id {
        Some(id) => Some(character_style(&doc.styles, id)?.id.clone()),
        None => None,
    };
    let Some((f, t)) = ends(doc, from, to) else {
        return Ok(false);
    };
    let styles = doc.styles.clone();
    let mut changed = false;
    for path in paths_between(doc, &f.path, &t.path) {
        let Some(p) = doc.paragraph(&path) else {
            continue;
        };
        let a = if path == f.path { f.offset } else { 0 };
        let b = if path == t.path { t.offset } else { p.len() };
        let mut start = 0;
        let mut needed = false;
        for run in &p.runs {
            let end = start + run.text.len();
            if gives_style(run) && start < b && end > a && run.style != wanted {
                needed = true;
            }
            start = end;
        }
        if !needed || a >= b {
            continue;
        }
        let Some(p) = doc.paragraph_mut(&path) else {
            continue;
        };
        split_run(p, b);
        split_run(p, a);
        let base = p.base.clone();
        let mut start = 0;
        for run in &mut p.runs {
            let end = start + run.text.len();
            if gives_style(run) && start >= a && end <= b && run.style != wanted {
                run.look = restyled_look(
                    &styles,
                    &run.look,
                    run.style.as_deref(),
                    wanted.as_deref(),
                    &base,
                );
                run.style = wanted.clone();
            }
            start = end;
        }
        merge_runs(p);
        changed = true;
    }
    Ok(changed)
}

fn validate(patch: &CharPatch) -> Result<(), StyleError> {
    if let Some(size) = patch.size
        && !(size.is_finite() && (MIN_STYLE_SIZE..=MAX_STYLE_SIZE).contains(&size))
    {
        return Err(StyleError::BadValue(StyleField::Size));
    }
    Ok(())
}

/// Set the fields of `patch` on the character style `id`; the styles based
/// on it, the runs that have it and the paragraph style it is linked to
/// follow (see the module documentation). `Ok(false)` where nothing
/// changes. Errors (nothing changed): `UnknownStyle`, `NotCharacterStyle`,
/// `BadValue(Size)`, and for `based_on` `UnknownBase`, `BasedOnWrongKind`,
/// `BasedOnSelf`, `BasedOnCycle`.
pub fn modify_character_style(
    doc: &mut Document,
    id: &str,
    patch: &CharPatch,
) -> Result<bool, StyleError> {
    character_style(&doc.styles, id)?;
    validate(patch)?;
    let new_parent = match &patch.based_on {
        Some(Some(parent)) => Some(Some(check_parent(&doc.styles, id, parent)?)),
        Some(None) => Some(None),
        None => None,
    };
    let (rf, look) = patch_values(patch);
    let mut sheet = (*doc.styles).clone();
    let mut parent_changed = false;
    if let Some(parent) = &new_parent {
        parent_changed = set_parent(&mut sheet, id, parent.as_ref())?;
    }
    put_fields(
        &mut sheet,
        id,
        ParaFields::NONE,
        &ParaProps::default(),
        rf,
        &look,
    );
    if sheet == *doc.styles {
        return Ok(false);
    }
    let key = sheet
        .get(id)
        .map(|s| s.id.clone())
        .ok_or(StyleError::UnknownStyle)?;
    record(
        &mut sheet,
        &key,
        ParaFields::NONE,
        rf,
        false,
        parent_changed,
    );
    follow_link(&mut sheet, id, rf, &look);
    restyle(doc, Arc::new(sheet));
    Ok(true)
}

/// The index of the run the offset is in (at the end of a run, the one
/// before), among the runs that can have a style.
fn run_index(p: &crate::Paragraph, offset: usize) -> Option<usize> {
    let mut start = 0;
    let mut before = None;
    for (i, run) in p.runs.iter().enumerate() {
        let end = start + run.text.len();
        if gives_style(run) {
            if start <= offset && offset < end {
                return Some(i);
            }
            if end == offset {
                before = Some(i);
            }
        }
        start = end;
    }
    before
}

/// The run at `at` and its paragraph's base look.
fn run_at<'a>(doc: &'a Document, at: &Pos) -> Option<(&'a Run, &'a RunLook)> {
    let p = doc.paragraph(&at.path)?;
    let i = run_index(p, at.offset)?;
    Some((&p.runs[i], &p.base))
}

/// The run fields and look that the run at `at` sets by itself: where its
/// look differs from what its paragraph's base and its character style give.
fn direct_of(doc: &Document, at: &Pos) -> Result<(RunFields, RunLook), StyleError> {
    let (run, base) = run_at(doc, at).ok_or(StyleError::NoParagraph)?;
    let plain = super::style::char_look(&doc.styles, base, run.style.as_deref());
    let fields = RunFields(RunFields::differing(&run.look, &plain).0 & PATCHABLE.0);
    Ok((fields, run.look.clone()))
}

/// The fields the character style dialog sets.
const PATCHABLE: RunFields = RunFields(
    RunFields::FONT.0
        | RunFields::EAST_ASIAN_FONT.0
        | RunFields::SIZE.0
        | RunFields::BOLD.0
        | RunFields::ITALIC.0
        | RunFields::UNDERLINE.0
        | RunFields::STRIKE.0
        | RunFields::COLOR.0
        | RunFields::HIGHLIGHT.0,
);

/// Make a new character style named `name` (trimmed; 1 to
/// [`super::style::MAX_STYLE_NAME`] characters, not the name of a style,
/// ignoring case), based on the character style `based_on` (or none), and
/// return its id. With `from`, the style takes the run properties the run
/// at that position sets by itself (font, size, bold, italic, underline,
/// strike, colour, highlight) and the run is given the style; its look does
/// not change. Errors (nothing changed): `EmptyName`, `NameTooLong`,
/// `NameTaken`, `UnknownBase` (no such style), `BasedOnWrongKind`,
/// `NoParagraph` (`from` is no text).
pub fn add_character_style(
    doc: &mut Document,
    name: &str,
    based_on: Option<&str>,
    from: Option<&Pos>,
) -> Result<Arc<str>, StyleError> {
    let name = checked_name(&doc.styles, name)?;
    let parent = match based_on {
        Some(id) => {
            let found = doc.styles.get(id).ok_or(StyleError::UnknownBase)?;
            if found.kind != StyleKind::Character {
                return Err(StyleError::BasedOnWrongKind);
            }
            Some(found.id.clone())
        }
        None => None,
    };
    let (rf, look) = match from {
        Some(at) => direct_of(doc, at)?,
        None => (RunFields::NONE, RunLook::default()),
    };
    let mut sheet = (*doc.styles).clone();
    let id = fresh_id(&sheet, &name);
    let mut run = match parent.as_deref().and_then(|p| sheet.get(p)) {
        Some(p) => p.run.clone(),
        None => sheet.default_run.clone(),
    };
    RunFields::copy(rf, &look, &mut run);
    sheet.styles.push(Style {
        id: id.clone(),
        name,
        kind: StyleKind::Character,
        based_on: parent,
        next: None,
        para: ParaProps::default(),
        run,
        hidden: false,
        quick: true,
        priority: 99,
        own_para: ParaFields::NONE,
        own_run: rf,
    });
    sheet.edits.push(StyleEdit {
        id: id.clone(),
        added: true,
        para: ParaFields::NONE,
        run: rf,
        next: false,
        based_on: false,
    });
    doc.styles = Arc::new(sheet);
    if let Some(at) = from {
        give_run(doc, at, &id);
    }
    Ok(id)
}

/// Give the run at `at` the style `id`; its look stays as it is.
fn give_run(doc: &mut Document, at: &Pos, id: &Arc<str>) {
    let Some(p) = doc.paragraph_mut(&at.path) else {
        return;
    };
    if let Some(i) = run_index(p, at.offset) {
        p.runs[i].style = Some(id.clone());
    }
}

/// "Update the style to match the selection": the character style `id`
/// takes the run properties the run at `at` sets by itself, as
/// [`modify_character_style`] would set them. `Ok(false)` where the run
/// sets nothing of its own.
pub fn update_character_style_from(
    doc: &mut Document,
    id: &str,
    at: &Pos,
) -> Result<bool, StyleError> {
    character_style(&doc.styles, id)?;
    let (rf, look) = direct_of(doc, at)?;
    if rf.is_empty() {
        return Ok(false);
    }
    let mut sheet = (*doc.styles).clone();
    put_fields(
        &mut sheet,
        id,
        ParaFields::NONE,
        &ParaProps::default(),
        rf,
        &look,
    );
    if sheet == *doc.styles {
        return Ok(false);
    }
    let key = sheet
        .get(id)
        .map(|s| s.id.clone())
        .ok_or(StyleError::UnknownStyle)?;
    record(&mut sheet, &key, ParaFields::NONE, rf, false, false);
    follow_link(&mut sheet, id, rf, &look);
    restyle(doc, Arc::new(sheet));
    Ok(true)
}
