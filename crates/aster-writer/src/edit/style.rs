//! Paragraph styles: what a style sets, changing a style, making a new one,
//! and "update the style to match the selection".
//!
//! **What a style sets.** Every [`Style`] keeps, besides its final look, the
//! fields it sets itself ([`Style::own_para`], [`Style::own_run`]); the other
//! fields come from the style it is based on. [`style_format`] says what a
//! style comes to, for a dialog.
//!
//! **Changing a style.** [`modify_style`] sets the fields of a [`StylePatch`]
//! on the style; the styles based on it follow in every field they do not
//! set themselves. Every paragraph and run in every story whose look came
//! from them is resolved again ([`restyle`]): a field of a paragraph or run
//! follows the style unless its own formatting sets it. Which fields the
//! formatting of a paragraph or run read from a file sets is kept in its
//! source; for ones made here, and for ones whose value has been changed since
//! reading, a value that differs from what the old style gave counts as set
//! by hand. A run whose character style sets a field keeps that
//! field. Two simplifications: a paragraph that is a list item with a list of
//! its own keeps its indents (the list level's indents win over the style's
//! in the file format), and in a table cell the table style's value shows
//! through only where the style never set the field.
//!
//! Styles changed since the file was read are listed in
//! [`crate::StyleSheet::edits`]: saving rewrites `styles.xml` only inside
//! those, and the paragraphs and runs whose look only followed the style are
//! written back as they were read.
//!
//! Changing styles is not tracked as a change, with tracking on or off.

use std::collections::HashMap;
use std::sync::Arc;

use crate::{
    Align, Document, LineSpacing, ParaFields, ParaProps, Paragraph, Path, Pos, Rgba, RunFields,
    RunLook, RunSource, StyleEdit, StyleKind, StyleSheet, Twips, Underline,
};

use super::para::{MAX_INDENT, MAX_MULTIPLE, MAX_SPACING, MIN_EXACT_LINE, MIN_MULTIPLE};
use super::{cell_layer_of, rebase_look, style_base};

/// The longest style name, in characters.
pub const MAX_STYLE_NAME: usize = 100;
/// The smallest and largest text size a style can have, points (what the
/// font size box takes).
pub const MIN_STYLE_SIZE: f32 = 1.0;
pub const MAX_STYLE_SIZE: f32 = 1638.0;

/// The fields of the paragraph fields a style can set from here.
const STYLE_PARA: ParaFields = ParaFields(
    ParaFields::ALIGN.0
        | ParaFields::LEFT.0
        | ParaFields::RIGHT.0
        | ParaFields::FIRST.0
        | ParaFields::BEFORE.0
        | ParaFields::AFTER.0
        | ParaFields::LINE.0
        | ParaFields::CONTEXTUAL.0
        | ParaFields::KEEP_NEXT.0
        | ParaFields::KEEP_LINES.0
        | ParaFields::PAGE_BREAK.0
        | ParaFields::WIDOW.0
        | ParaFields::OUTLINE.0
        | ParaFields::TABS.0
        | ParaFields::SNAP.0,
);

/// What a paragraph style comes to (resolved, down to the document
/// defaults): what the style dialog shows.
#[derive(Clone, Debug, PartialEq)]
pub struct StyleFormat {
    pub id: Arc<str>,
    pub name: String,
    pub based_on: Option<Arc<str>>,
    /// The style of the paragraph after one of this style; `None` for the
    /// same style.
    pub next: Option<Arc<str>>,
    pub font: Option<Arc<str>>,
    pub east_asian_font: Option<Arc<str>>,
    /// Points.
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: Option<Underline>,
    /// `None` for automatic.
    pub color: Option<Rgba>,
    pub align: Align,
    /// Twips.
    pub left_indent: Twips,
    pub right_indent: Twips,
    /// Positive for a first-line indent, negative for a hanging one.
    pub first_line: Twips,
    pub space_before: Twips,
    pub space_after: Twips,
    pub line: LineSpacing,
    pub keep_with_next: bool,
    pub page_break_before: bool,
}

/// The fields to change in a style: what is `Some` is set. Lengths are
/// twips, the size is points.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StylePatch {
    pub font: Option<Option<Arc<str>>>,
    pub east_asian_font: Option<Option<Arc<str>>>,
    pub size: Option<f32>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<Option<Underline>>,
    pub color: Option<Option<Rgba>>,
    pub align: Option<Align>,
    pub left_indent: Option<Twips>,
    pub right_indent: Option<Twips>,
    pub first_line: Option<Twips>,
    pub space_before: Option<Twips>,
    pub space_after: Option<Twips>,
    pub line: Option<LineSpacing>,
    pub keep_with_next: Option<bool>,
    pub page_break_before: Option<bool>,
    /// The style after this one: `Some(None)` for the same style.
    pub next: Option<Option<Arc<str>>>,
}

/// A field of a [`StylePatch`], for a refusal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StyleField {
    Size,
    LeftIndent,
    RightIndent,
    FirstLine,
    SpaceBefore,
    SpaceAfter,
    LineSpacing,
    Next,
}

/// Why a style change was refused; nothing changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StyleError {
    /// No such style in the style sheet.
    UnknownStyle,
    /// Only paragraph styles can be changed or made.
    NotParagraphStyle,
    /// The name is empty.
    EmptyName,
    /// The name is longer than [`MAX_STYLE_NAME`] characters.
    NameTooLong,
    /// A style of that name (ignoring case) exists.
    NameTaken,
    /// The style to base the new one on does not exist.
    UnknownBase,
    /// The place to take the formatting from is no paragraph.
    NoParagraph,
    /// A value out of range, naming the field.
    BadValue(StyleField),
}

fn validate(sheet: &StyleSheet, patch: &StylePatch) -> Result<(), StyleError> {
    let bad = StyleError::BadValue;
    if let Some(size) = patch.size
        && !(size.is_finite() && (MIN_STYLE_SIZE..=MAX_STYLE_SIZE).contains(&size))
    {
        return Err(bad(StyleField::Size));
    }
    let within = |v: Option<Twips>, low: Twips, field| match v {
        Some(v) if !(low..=MAX_INDENT).contains(&v) => Err(bad(field)),
        _ => Ok(()),
    };
    within(patch.left_indent, -MAX_INDENT, StyleField::LeftIndent)?;
    within(patch.right_indent, -MAX_INDENT, StyleField::RightIndent)?;
    within(patch.first_line, -MAX_INDENT, StyleField::FirstLine)?;
    within(patch.space_before, 0, StyleField::SpaceBefore)?;
    within(patch.space_after, 0, StyleField::SpaceAfter)?;
    match patch.line {
        Some(LineSpacing::Multiple(m)) if !(MIN_MULTIPLE..=MAX_MULTIPLE).contains(&m) => {
            Err(bad(StyleField::LineSpacing))
        }
        Some(LineSpacing::AtLeast(h)) if !(0..=MAX_SPACING).contains(&h) => {
            Err(bad(StyleField::LineSpacing))
        }
        Some(LineSpacing::Exactly(h)) if !(MIN_EXACT_LINE..=MAX_SPACING).contains(&h) => {
            Err(bad(StyleField::LineSpacing))
        }
        _ => Ok(()),
    }?;
    if let Some(Some(next)) = &patch.next
        && !sheet
            .get(next)
            .is_some_and(|s| s.kind == StyleKind::Paragraph)
    {
        return Err(bad(StyleField::Next));
    }
    Ok(())
}

/// What the paragraph style `id` comes to; `None` if there is no such
/// paragraph style.
pub fn style_format(doc: &Document, id: &str) -> Option<StyleFormat> {
    let style = doc.styles.get(id)?;
    if style.kind != StyleKind::Paragraph {
        return None;
    }
    Some(StyleFormat {
        id: style.id.clone(),
        name: style.name.clone(),
        based_on: style.based_on.clone(),
        next: style.next.clone(),
        font: style.run.font.clone(),
        east_asian_font: style.run.east_asian_font.clone(),
        size: style.run.size,
        bold: style.run.bold,
        italic: style.run.italic,
        underline: style.run.underline,
        color: style.run.color,
        align: style.para.align,
        left_indent: style.para.indent_left,
        right_indent: style.para.indent_right,
        first_line: style.para.first_line,
        space_before: style.para.space_before,
        space_after: style.para.space_after,
        line: style.para.line,
        keep_with_next: style.para.keep_next,
        page_break_before: style.para.page_break_before,
    })
}

/// The fields a patch sets, and a props and look carrying its values.
fn patch_values(patch: &StylePatch) -> (ParaFields, ParaProps, RunFields, RunLook) {
    let mut pf = ParaFields::NONE;
    let mut props = ParaProps::default();
    let mut rf = RunFields::NONE;
    let mut look = RunLook::default();
    macro_rules! para {
        ($patch:ident => $flag:ident, $($field:ident = $value:expr),+) => {
            if let Some(v) = &patch.$patch {
                pf.insert(ParaFields::$flag);
                let v = v.clone();
                $( props.$field = $value(v); )+
            }
        };
    }
    para!(align => ALIGN, align = |v| v);
    para!(left_indent => LEFT, indent_left = |v| v);
    para!(right_indent => RIGHT, indent_right = |v| v);
    para!(first_line => FIRST, first_line = |v| v);
    para!(space_before => BEFORE, space_before = |v| v, space_before_auto = |_| false);
    para!(space_after => AFTER, space_after = |v| v, space_after_auto = |_| false);
    para!(line => LINE, line = |v| v);
    para!(keep_with_next => KEEP_NEXT, keep_next = |v| v);
    para!(page_break_before => PAGE_BREAK, page_break_before = |v| v);
    macro_rules! run {
        ($patch:ident => $flag:ident, $field:ident) => {
            if let Some(v) = &patch.$patch {
                rf.insert(RunFields::$flag);
                look.$field = v.clone();
            }
        };
    }
    run!(font => FONT, font);
    run!(east_asian_font => EAST_ASIAN_FONT, east_asian_font);
    run!(size => SIZE, size);
    run!(bold => BOLD, bold);
    run!(italic => ITALIC, italic);
    run!(underline => UNDERLINE, underline);
    run!(color => COLOR, color);
    (pf, props, rf, look)
}

/// The styles that take their look from `root`: `root` and every style based
/// on it, directly or not, with the styles between each of them and `root`
/// (itself included, `root` not).
fn dependents(sheet: &StyleSheet, root: &str) -> Vec<(usize, Vec<usize>)> {
    let mut out = Vec::new();
    for (i, style) in sheet.styles.iter().enumerate() {
        if style.kind != StyleKind::Paragraph {
            continue;
        }
        let mut between = vec![i];
        let mut at = style;
        let mut found = &*style.id == root;
        let mut guard = 0;
        while !found && guard < 32 {
            guard += 1;
            let Some(parent) = at.based_on.as_deref().and_then(|p| sheet.get(p)) else {
                break;
            };
            if &*parent.id == root {
                found = true;
                break;
            }
            let Some(pi) = sheet.styles.iter().position(|s| s.id == parent.id) else {
                break;
            };
            between.push(pi);
            at = parent;
        }
        if found {
            if &*style.id == root {
                between.clear();
            }
            out.push((i, between));
        }
    }
    out
}

/// Set the fields of `props` and `look` named by `pf` and `rf` on the style
/// `id` and on the styles based on it that do not set them themselves.
fn put_fields(
    sheet: &mut StyleSheet,
    id: &str,
    pf: ParaFields,
    props: &ParaProps,
    rf: RunFields,
    look: &RunLook,
) {
    let deps = dependents(sheet, id);
    for (i, between) in deps {
        let (own_p, own_r) =
            between
                .iter()
                .fold((ParaFields::NONE, RunFields::NONE), |(p, r), &b| {
                    (
                        p.union(sheet.styles[b].own_para),
                        r.union(sheet.styles[b].own_run),
                    )
                });
        let style = &mut sheet.styles[i];
        let is_root = &*style.id == id;
        let p = if is_root { pf } else { pf.without(own_p) };
        let r = if is_root { rf } else { rf.without(own_r) };
        ParaFields::copy(p, props, &mut style.para);
        RunFields::copy(r, look, &mut style.run);
        if is_root {
            style.own_para.insert(pf);
            style.own_run.insert(rf);
        }
    }
}

fn record(sheet: &mut StyleSheet, id: &Arc<str>, pf: ParaFields, rf: RunFields, next: bool) {
    match sheet.edits.iter_mut().find(|e| e.id == *id) {
        // A style made here is written whole.
        Some(edit) if edit.added => {}
        Some(edit) => {
            edit.para.insert(pf);
            edit.run.insert(rf);
            edit.next |= next;
        }
        None => sheet.edits.push(StyleEdit {
            id: id.clone(),
            added: false,
            para: pf,
            run: rf,
            next,
        }),
    }
}

/// Set the fields of `patch` on the paragraph style `id`, and resolve it, the
/// styles based on it, and every paragraph and run that takes its look from
/// them again (see the module documentation). `Ok(false)` where nothing
/// changes; an error (nothing changed) for a style that is not in the sheet
/// or not a paragraph style, and for a value out of range, naming the field.
pub fn modify_style(doc: &mut Document, id: &str, patch: &StylePatch) -> Result<bool, StyleError> {
    let style = doc.styles.get(id).ok_or(StyleError::UnknownStyle)?;
    if style.kind != StyleKind::Paragraph {
        return Err(StyleError::NotParagraphStyle);
    }
    validate(&doc.styles, patch)?;
    let (pf, props, rf, look) = patch_values(patch);
    let mut sheet = (*doc.styles).clone();
    put_fields(&mut sheet, id, pf, &props, rf, &look);
    let mut next_changed = false;
    if let Some(next) = &patch.next {
        let wanted = next
            .clone()
            .filter(|n| &**n != id)
            .and_then(|n| sheet.get(&n).map(|s| s.id.clone()));
        let style = sheet
            .styles
            .iter_mut()
            .find(|s| &*s.id == id)
            .ok_or(StyleError::UnknownStyle)?;
        if style.next != wanted {
            style.next = wanted;
            next_changed = true;
        }
    }
    if sheet == *doc.styles {
        return Ok(false);
    }
    let key = sheet
        .get(id)
        .map(|s| s.id.clone())
        .ok_or(StyleError::UnknownStyle)?;
    record(&mut sheet, &key, pf, rf, next_changed);
    restyle(doc, Arc::new(sheet));
    Ok(true)
}

/// A fresh style id from `name`: its letters and digits, made unique among
/// the ids of the sheet.
fn fresh_id(sheet: &StyleSheet, name: &str) -> Arc<str> {
    let mut base: String = name.chars().filter(|c| c.is_alphanumeric()).collect();
    if base.is_empty() {
        base = "Style".to_owned();
    }
    let taken = |id: &str| sheet.styles.iter().any(|s| s.id.eq_ignore_ascii_case(id));
    let mut id = base.clone();
    let mut n = 1;
    while taken(&id) {
        n += 1;
        id = format!("{base}{n}");
    }
    Arc::from(id)
}

/// The look all the text of `p` has in common: the first text run's look and
/// the fields in which the text differs (all of its text, or its mark for a
/// paragraph with none).
fn common_look(p: &Paragraph) -> (RunLook, RunFields) {
    let mut texts = p
        .runs
        .iter()
        .filter(|r| !r.text.is_empty() && !matches!(r.kind, crate::Inline::Marker));
    let Some(first) = texts.next() else {
        return (p.mark.clone(), RunFields::NONE);
    };
    let mut mixed = RunFields::NONE;
    for run in texts {
        mixed.insert(RunFields::differing(&first.look, &run.look));
    }
    (first.look.clone(), mixed)
}

/// The formatting of the paragraph `p` that a style would have to set for
/// the paragraph to look as it does with no direct formatting, against
/// `style`: the paragraph fields, the values, the run fields, the values.
fn match_of(
    p: &Paragraph,
    style_para: &ParaProps,
    style_run: &RunLook,
) -> (ParaFields, ParaProps, RunFields, RunLook) {
    let mut pf = ParaFields::differing(&p.props, style_para).union(ParaFields::NONE);
    pf = ParaFields(pf.0 & STYLE_PARA.0);
    // The indents of a list level belong to the list, not to the style.
    if p.props.list.is_some() {
        pf = pf.without(ParaFields::LEFT).without(ParaFields::FIRST);
    }
    let (look, mixed) = common_look(p);
    let rf = RunFields::differing(&look, style_run).without(mixed);
    (pf, p.props.clone(), rf, look)
}

/// Make a new paragraph style named `name` (trimmed), based on the paragraph
/// style `based_on` (`None`: the style of the paragraph `from` where given,
/// otherwise the document's default style), and return its id. With `from`,
/// the style takes the direct paragraph formatting of that paragraph and the
/// character formatting all of its text has in common as its own, and the
/// paragraph is given the style and loses that direct formatting (its runs
/// keep what they look like). The name must be 1 to [`MAX_STYLE_NAME`]
/// characters and not that of a style (ignoring case).
pub fn add_style(
    doc: &mut Document,
    name: &str,
    based_on: Option<&str>,
    from: Option<&Pos>,
) -> Result<Arc<str>, StyleError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(StyleError::EmptyName);
    }
    if name.chars().count() > MAX_STYLE_NAME {
        return Err(StyleError::NameTooLong);
    }
    let lower = name.to_lowercase();
    if doc
        .styles
        .styles
        .iter()
        .any(|s| s.name.to_lowercase() == lower)
    {
        return Err(StyleError::NameTaken);
    }
    let source = match from {
        Some(pos) => Some((
            pos.path.clone(),
            doc.paragraph(&pos.path)
                .ok_or(StyleError::NoParagraph)?
                .clone(),
        )),
        None => None,
    };
    let parent_id: Option<Arc<str>> = match based_on {
        Some(id) => {
            let parent = doc.styles.get(id).ok_or(StyleError::UnknownBase)?;
            if parent.kind != StyleKind::Paragraph {
                return Err(StyleError::UnknownBase);
            }
            Some(parent.id.clone())
        }
        None => source
            .as_ref()
            .and_then(|(_, p)| p.props.style.clone())
            .filter(|s| doc.styles.get(s).is_some())
            .or_else(|| doc.styles.default_style.clone()),
    };
    let (parent_para, parent_run) = {
        let (a, b) = doc.styles.paragraph_look(parent_id.as_deref());
        (a.clone(), b.clone())
    };
    let mut sheet = (*doc.styles).clone();
    let id = fresh_id(&sheet, name);
    let mut para = parent_para.clone();
    para.style = Some(id.clone());
    let mut run = parent_run.clone();
    let (mut own_para, mut own_run) = (ParaFields::NONE, RunFields::NONE);
    if let Some((_, p)) = &source {
        let (pf, props, rf, look) = match_of(p, &parent_para, &parent_run);
        ParaFields::copy(pf, &props, &mut para);
        RunFields::copy(rf, &look, &mut run);
        own_para = pf;
        own_run = rf;
    }
    sheet.styles.push(crate::Style {
        id: id.clone(),
        name: name.to_owned(),
        kind: StyleKind::Paragraph,
        based_on: parent_id,
        next: None,
        para,
        run,
        hidden: false,
        quick: true,
        priority: 99,
        own_para,
        own_run,
    });
    sheet.edits.push(StyleEdit {
        id: id.clone(),
        added: true,
        para: own_para,
        run: own_run,
        next: false,
    });
    doc.styles = Arc::new(sheet);
    if let Some((path, _)) = source {
        give_style(doc, &path, &id);
    }
    doc.renumber();
    Ok(id)
}

/// Give the paragraph at `path` the style `id` and take its direct
/// formatting away, keeping the list and what the look of its runs is.
fn give_style(doc: &mut Document, path: &Path, id: &Arc<str>) {
    let styles = doc.styles.clone();
    let layer = cell_layer_of(doc, path);
    let (mut props, base) = style_base(&styles, layer.as_deref(), Some(id));
    let Some(p) = doc.paragraph_mut(path) else {
        return;
    };
    if let Some(list) = p.props.list {
        props.list = Some(list);
        props.indent_left = p.props.indent_left;
        props.first_line = p.props.first_line;
    }
    for run in &mut p.runs {
        rebase_look(&mut run.look, &p.base, &base);
    }
    rebase_look(&mut p.mark, &p.base, &base);
    p.base = base;
    p.props = props;
}

/// "Update the style to match the selection": the paragraph style `id` takes
/// the formatting of the paragraph at `at` (its paragraph formatting and the
/// character formatting all of its text has in common) where that differs
/// from what the style gives, as [`modify_style`] would set it. `Ok(false)`
/// where the paragraph already looks like the style.
pub fn update_style_from(doc: &mut Document, id: &str, at: &Pos) -> Result<bool, StyleError> {
    let style = doc.styles.get(id).ok_or(StyleError::UnknownStyle)?;
    if style.kind != StyleKind::Paragraph {
        return Err(StyleError::NotParagraphStyle);
    }
    let p = doc.paragraph(&at.path).ok_or(StyleError::NoParagraph)?;
    let (pf, props, rf, look) = match_of(p, &style.para, &style.run);
    if pf.is_empty() && rf.is_empty() {
        return Ok(false);
    }
    let mut sheet = (*doc.styles).clone();
    put_fields(&mut sheet, id, pf, &props, rf, &look);
    let key = style.id.clone();
    record(&mut sheet, &key, pf, rf, false);
    restyle(doc, Arc::new(sheet));
    Ok(true)
}

// ---------------------------------------------------------------------------
// Resolving paragraphs and runs again
// ---------------------------------------------------------------------------

/// Put `new` in place of the document's style sheet, and give every
/// paragraph and run the values its style now gives in the fields it did not
/// set itself (see the module documentation). The sources of paragraphs and
/// runs that were read are updated the same way, so that a paragraph whose
/// look only followed its style is still as read.
pub fn restyle(doc: &mut Document, new: Arc<StyleSheet>) {
    let old = doc.styles.clone();
    if Arc::ptr_eq(&old, &new) {
        return;
    }
    let mut paths: Vec<Path> = Vec::new();
    for story in doc.all_stories() {
        for (path, p) in doc.paragraphs_in(story) {
            let style = p.props.style.as_deref();
            let (po, ro) = old.paragraph_look(style);
            let (pn, rn) = new.paragraph_look(style);
            if po != pn || ro != rn {
                paths.push(path);
            }
        }
    }
    for path in paths {
        if let Some(p) = doc.paragraph_mut(&path) {
            restyle_paragraph(p, &old, &new);
        }
    }
    doc.styles = new;
    doc.renumber();
}

fn restyle_paragraph(p: &mut Paragraph, old: &StyleSheet, new: &StyleSheet) {
    let style = p.props.style.clone();
    let (po, ro) = old.paragraph_look(style.as_deref());
    let (pn, rn) = new.paragraph_look(style.as_deref());
    let pchg = ParaFields::differing(po, pn);
    let rchg = RunFields::differing(ro, rn);
    let list_wins = |props: &ParaProps| props.list.is_some() && po.list.is_none();
    let follow_para = |direct: ParaFields, props: &ParaProps| {
        let mut f = pchg.without(direct);
        if list_wins(props) {
            f = f.without(ParaFields::LEFT).without(ParaFields::FIRST);
        }
        f
    };

    // The paragraph's properties.
    let direct = match &p.source {
        Some(s) => s.direct.union(ParaFields::differing(&p.props, &s.props)),
        None => ParaFields::differing(&p.props, po),
    };
    let f = follow_para(direct, &p.props);
    ParaFields::copy(f, pn, &mut p.props);

    // What the runs and the mark were before, for telling what was set by
    // hand where nothing says.
    let old_base = p.base.clone();
    let mark_direct = match &p.source {
        Some(s) => s.mark_direct.union(RunFields::differing(&p.mark, &s.mark)),
        None => RunFields::differing(&p.mark, &old_base),
    };
    let mark_owned = p
        .source
        .as_ref()
        .and_then(|s| s.mark_style.as_deref())
        .and_then(|id| new.get(id))
        .map_or(RunFields::NONE, |s| s.own_run);
    RunFields::copy(
        rchg.without(mark_direct).without(mark_owned),
        rn,
        &mut p.mark,
    );
    RunFields::copy(rchg, rn, &mut p.base);

    // The formatting the tracked changes keep as it was: what the style gave
    // it follows the style (a style change is not a tracked change), what
    // was set by hand stays, so that rejecting gives the old direct
    // formatting on the new style.
    if let Some(was) = &p.changes.was {
        let mut made = (**was).clone();
        if let Some(props) = &mut made.props {
            let direct = ParaFields::differing(props, po);
            ParaFields::copy(pchg.without(direct), pn, props);
        }
        if let Some(mark) = &mut made.mark {
            let direct = RunFields::differing(mark, &old_base);
            RunFields::copy(rchg.without(direct).without(mark_owned), rn, mark);
        }
        p.changes.was = Some(Arc::new(made));
    }
    for run in &mut p.runs {
        if let Some(was) = &run.was {
            let owned = was
                .style
                .as_deref()
                .and_then(|s| new.get(s))
                .map_or(RunFields::NONE, |s| s.own_run);
            let mut made = (**was).clone();
            let direct = RunFields::differing(&made.look, &old_base);
            RunFields::copy(rchg.without(direct).without(owned), rn, &mut made.look);
            run.was = Some(Arc::new(made));
        }
    }

    // The sources.
    let mut renamed: HashMap<*const RunSource, Arc<RunSource>> = HashMap::new();
    let mut next_source = None;
    if let Some(src) = &p.source {
        let mut s = (**src).clone();
        let f = follow_para(s.direct, &s.props);
        ParaFields::copy(f, pn, &mut s.props);
        RunFields::copy(
            rchg.without(s.mark_direct).without(mark_owned),
            rn,
            &mut s.mark,
        );
        s.runs = s
            .runs
            .iter()
            .map(|r| {
                let made = rebased_source(r, rchg, rn, new);
                renamed.insert(Arc::as_ptr(r), made.clone());
                made
            })
            .collect();
        next_source = Some(Arc::new(s));
    }

    for run in &mut p.runs {
        let owned = run
            .style
            .as_deref()
            .and_then(|s| new.get(s))
            .map_or(RunFields::NONE, |s| s.own_run);
        let direct = match &run.source {
            Some(s) => s.direct.union(RunFields::differing(&run.look, &s.look)),
            None => RunFields::differing(&run.look, &old_base),
        };
        RunFields::copy(rchg.without(direct).without(owned), rn, &mut run.look);
        if let Some(src) = &run.source {
            let made = renamed
                .get(&Arc::as_ptr(src))
                .cloned()
                .unwrap_or_else(|| rebased_source(src, rchg, rn, new));
            run.source = Some(made);
        }
    }
    if let Some(s) = next_source {
        p.source = Some(s);
    }
}

fn rebased_source(
    src: &Arc<RunSource>,
    rchg: RunFields,
    rn: &RunLook,
    new: &StyleSheet,
) -> Arc<RunSource> {
    let owned = src
        .style
        .as_deref()
        .and_then(|s| new.get(s))
        .map_or(RunFields::NONE, |s| s.own_run);
    let mut made = (**src).clone();
    RunFields::copy(rchg.without(made.direct).without(owned), rn, &mut made.look);
    Arc::new(made)
}
