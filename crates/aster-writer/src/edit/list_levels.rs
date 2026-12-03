//! Multilevel lists: the levels of a list as a dialog shows them, editing a
//! level, the multilevel presets, and moving items between levels.
//!
//! **A level belongs to the definition.** The lists of a document are
//! instances (`w:num`) of definitions (`w:abstractNum`); the levels are the
//! definition's. [`set_list_level`] therefore changes the level of every list
//! of the definition of the list at the caret, and so changes every
//! paragraph in the document that is an item of any of them (the items at
//! that level whose indents were the level's follow the new indents; indents
//! an item set itself stay). Only the restart of a list (`startOverride`,
//! "restart numbering", "set value") is the list's own and is not touched.
//!
//! **Presets.** [`apply_preset`] puts the paragraphs of a range on a list of
//! nine levels of one of the [`MultilevelPreset`] shapes; items keep the level
//! they were on, other paragraphs go to level 0, and the paragraph before the
//! range joins when it is on a list of the same shape. The chapter preset
//! instead links the list to the heading styles (Heading 1 to 9: the paragraph
//! styles whose outline level is 0 to 8 and whose id or name says so): the
//! styles get the list (they are changed, and so is `styles.xml` when saved)
//! and every paragraph of those styles in the document becomes an item at the
//! level of its heading.
//!
//! Moving items between levels is [`super::change_level`]; [`can_change_level`]
//! says whether it would move anything. None of these is recorded as a tracked
//! change here; the view records [`super::change_level`] as formatting.

use std::collections::HashMap;
use std::sync::Arc;

use crate::numbering::sample_label;
use crate::{
    Align, Document, List, ListLevel, ListRef, NumberFormat, Numbering, ParaFields, Path, Pos,
    RunFields, StyleKind, Suffix, Twips,
};

use super::style::record;
use super::{ends, paths_between};

/// The largest start value of a level.
pub const MAX_LEVEL_START: u32 = 32_767;
/// The largest number position or text indent, twips (1584 points).
pub const MAX_LEVEL_POSITION: Twips = 31_680;
/// The longest level text, in characters.
pub const MAX_LEVEL_TEXT: usize = 64;
/// Levels a list has.
pub const LEVELS: usize = 9;

/// Why a level change was refused; nothing changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListLevelError {
    /// The paragraph is no item of a list.
    NotInList,
    /// The level is not 0 to 8.
    LevelOutOfRange,
    /// The level text is empty, too long, or has a `%` that is not `%1` to
    /// `%<level + 1>` (a level can show its own number and those of the
    /// levels above it).
    BadPattern,
    /// The start value is over [`MAX_LEVEL_START`].
    StartOutOfRange,
    /// A number position or text indent that is negative or over
    /// [`MAX_LEVEL_POSITION`].
    PositionOutOfRange,
    /// The number format is one the document names but this editor does not
    /// know (`NumberFormat::Other`).
    UnknownFormat,
    /// The chapter preset finds no heading style.
    NoHeadingStyles,
}

/// One level of a list, for a dialog.
#[derive(Clone, Debug, PartialEq)]
pub struct LevelInfo {
    /// 0 to 8.
    pub level: u8,
    pub format: NumberFormat,
    /// The level text: `%1.%2`, or the bullet.
    pub text: String,
    pub start: u32,
    /// The level starts again after a higher level is counted (the
    /// default); `false` when it never does.
    pub restart_after_higher: bool,
    pub align: Align,
    /// Where the number is, from the margin, twips.
    pub number_position: Twips,
    /// Where the text (and the lines after the first) start, twips.
    pub text_indent: Twips,
    pub suffix: Suffix,
    /// The heading style linked to the level.
    pub linked_style: Option<Arc<str>>,
    /// What the first item of the level shows: `1.1.` and so on.
    pub sample: String,
}

/// The fields of a level to change: what is `Some` is set. Positions are
/// twips.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LevelPatch {
    pub format: Option<NumberFormat>,
    pub text: Option<String>,
    pub start: Option<u32>,
    pub restart_after_higher: Option<bool>,
    pub align: Option<Align>,
    pub number_position: Option<Twips>,
    pub text_indent: Option<Twips>,
    pub suffix: Option<Suffix>,
}

/// The shapes of multilevel lists the menu offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MultilevelPreset {
    /// `1`, `1.1`, `1.1.1`
    Legal,
    /// `1)`, `a)`, `i)`
    ParenOutline,
    /// `1.`, `a.`, `i.` (Word's default outline)
    Outline,
    /// `●`, `○`, `■`, repeating
    Bullets,
    /// `1`, `1.1`, `1.1.1` linked to Heading 1 to 9
    Chapter,
}

impl MultilevelPreset {
    pub const ALL: [MultilevelPreset; 5] = [
        MultilevelPreset::Legal,
        MultilevelPreset::ParenOutline,
        MultilevelPreset::Outline,
        MultilevelPreset::Bullets,
        MultilevelPreset::Chapter,
    ];

    /// The labels of the first three levels, as the menu shows them.
    pub fn sample(self) -> &'static str {
        match self {
            MultilevelPreset::Legal | MultilevelPreset::Chapter => "1 / 1.1 / 1.1.1",
            MultilevelPreset::ParenOutline => "1) / a) / i)",
            MultilevelPreset::Outline => "1. / a. / i.",
            MultilevelPreset::Bullets => "● / ○ / ■",
        }
    }
}

/// The level `index` of a preset; `style` is the heading style of the chapter
/// preset.
fn preset_level(preset: MultilevelPreset, index: usize, style: Option<Arc<str>>) -> ListLevel {
    let n = index + 1;
    let cycle = |a: NumberFormat, b: NumberFormat, c: NumberFormat| [a, b, c][index % 3].clone();
    let numbers = || {
        cycle(
            NumberFormat::Decimal,
            NumberFormat::LowerLetter,
            NumberFormat::LowerRoman,
        )
    };
    let dotted = |upto: usize| {
        (1..=upto)
            .map(|i| format!("%{i}"))
            .collect::<Vec<_>>()
            .join(".")
    };
    let (format, text) = match preset {
        MultilevelPreset::Legal | MultilevelPreset::Chapter => (NumberFormat::Decimal, dotted(n)),
        MultilevelPreset::ParenOutline => (numbers(), format!("%{n})")),
        MultilevelPreset::Outline => (numbers(), format!("%{n}.")),
        MultilevelPreset::Bullets => (NumberFormat::Bullet, ["●", "○", "■"][index % 3].to_owned()),
    };
    let (indent_left, first_line) = match preset {
        MultilevelPreset::Legal | MultilevelPreset::Chapter => {
            let left = 432 + 144 * index as Twips;
            (left, -left)
        }
        _ => (720 + 360 * index as Twips, -360),
    };
    ListLevel {
        format,
        text,
        indent_left,
        first_line,
        style,
        ..ListLevel::default()
    }
}

fn blank_level(index: usize) -> ListLevel {
    super::list::level_for(super::list::ListKind::Number, index)
}

fn info(list: &List, index: usize) -> LevelInfo {
    let fallback;
    let level = match list.levels.get(index) {
        Some(l) => l,
        None => {
            fallback = blank_level(index);
            &fallback
        }
    };
    let shown = List {
        levels: (0..LEVELS)
            .map(|i| {
                list.levels
                    .get(i)
                    .cloned()
                    .unwrap_or_else(|| blank_level(i))
            })
            .collect(),
        ..list.clone()
    };
    LevelInfo {
        level: index as u8,
        format: level.format.clone(),
        text: level.text.clone(),
        start: level.start,
        restart_after_higher: level.restart_after != Some(0),
        align: level.align,
        number_position: (level.indent_left + level.first_line).max(0),
        text_indent: level.indent_left,
        suffix: level.suffix,
        linked_style: level.style.clone(),
        sample: sample_label(&shown, index),
    }
}

/// The nine levels of the list the paragraph at `at` is an item of; `None`
/// where it is no item. A list with fewer levels shows the usual ones for the
/// rest.
pub fn list_levels(doc: &Document, at: &Pos) -> Option<Vec<LevelInfo>> {
    let r = doc.paragraph(&at.path)?.props.list?;
    let list = doc.numbering.get(r.list)?;
    Some((0..LEVELS).map(|i| info(list, i)).collect())
}

/// The level text is valid for level `level`: not empty, at most
/// [`MAX_LEVEL_TEXT`] characters, and a number format's `%` is followed by
/// a digit from 1 to `level + 1`.
pub fn validate_level_text(
    text: &str,
    format: &NumberFormat,
    level: usize,
) -> Result<(), ListLevelError> {
    let count = text.chars().count();
    if count == 0 || count > MAX_LEVEL_TEXT {
        return Err(ListLevelError::BadPattern);
    }
    if matches!(format, NumberFormat::Bullet) {
        return Ok(());
    }
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            continue;
        }
        match chars.next().and_then(|d| d.to_digit(10)) {
            Some(d) if (1..=level as u32 + 1).contains(&d) => {}
            _ => return Err(ListLevelError::BadPattern),
        }
    }
    Ok(())
}

fn default_text(format: &NumberFormat, level: usize) -> String {
    if matches!(format, NumberFormat::Bullet) {
        ["•", "◦", "▪"][level % 3].to_owned()
    } else {
        format!("%{}.", level + 1)
    }
}

fn checked(patch: &LevelPatch, old: &ListLevel, level: usize) -> Result<ListLevel, ListLevelError> {
    let mut new = old.clone();
    if let Some(format) = &patch.format {
        if matches!(format, NumberFormat::Other(_)) {
            return Err(ListLevelError::UnknownFormat);
        }
        new.format = format.clone();
        let was_bullet = matches!(old.format, NumberFormat::Bullet);
        if was_bullet != matches!(format, NumberFormat::Bullet) && patch.text.is_none() {
            new.text = default_text(format, level);
        }
    }
    if let Some(text) = &patch.text {
        new.text = text.clone();
    }
    validate_level_text(&new.text, &new.format, level)?;
    if let Some(start) = patch.start {
        if start > MAX_LEVEL_START {
            return Err(ListLevelError::StartOutOfRange);
        }
        new.start = start;
    }
    if let Some(yes) = patch.restart_after_higher {
        new.restart_after = if yes {
            old.restart_after.filter(|&n| n != 0)
        } else {
            Some(0)
        };
    }
    if let Some(align) = patch.align {
        new.align = align;
    }
    if let Some(suffix) = patch.suffix {
        new.suffix = suffix;
    }
    let in_range = |v: Twips| (0..=MAX_LEVEL_POSITION).contains(&v);
    let position = patch
        .number_position
        .unwrap_or((old.indent_left + old.first_line).max(0));
    let indent = patch.text_indent.unwrap_or(old.indent_left);
    if !in_range(position) || !in_range(indent) {
        return Err(ListLevelError::PositionOutOfRange);
    }
    if patch.number_position.is_some() || patch.text_indent.is_some() {
        new.indent_left = indent;
        new.first_line = position - indent;
    }
    Ok(new)
}

/// Change level `level` (0 to 8) of the list the paragraph at `at` is an item
/// of, and of every list of its definition (see the module documentation).
/// `Ok(false)` where nothing changes. Errors (nothing changed):
/// [`ListLevelError`].
pub fn set_list_level(
    doc: &mut Document,
    at: &Pos,
    level: u8,
    patch: &LevelPatch,
) -> Result<bool, ListLevelError> {
    let index = usize::from(level);
    if index >= LEVELS {
        return Err(ListLevelError::LevelOutOfRange);
    }
    let r = doc
        .paragraph(&at.path)
        .and_then(|p| p.props.list)
        .ok_or(ListLevelError::NotInList)?;
    let own = doc.numbering.get(r.list).ok_or(ListLevelError::NotInList)?;
    let definition = own.definition;
    let old = own
        .levels
        .get(index)
        .cloned()
        .unwrap_or_else(|| blank_level(index));
    let new = checked(patch, &old, index)?;
    if new == old && own.levels.len() > index {
        return Ok(false);
    }
    // The indents each list of the definition had at this level.
    let mut was: HashMap<u32, (Twips, Twips)> = HashMap::new();
    let numbering = Arc::make_mut(&mut doc.numbering);
    for list in numbering
        .lists
        .iter_mut()
        .filter(|l| l.definition == definition)
    {
        while list.levels.len() <= index {
            let at = list.levels.len();
            list.levels.push(blank_level(at));
        }
        let slot = &mut list.levels[index];
        was.insert(list.id, (slot.indent_left, slot.first_line));
        let restart = slot.restart;
        *slot = new.clone();
        slot.restart = restart;
        // A level's link to a style is not changed here.
        slot.style = old.style.clone();
    }
    // The items whose indents were the level's follow it.
    let mut paths: Vec<Path> = Vec::new();
    for story in doc.all_stories() {
        for (path, p) in doc.paragraphs_in(story) {
            if let Some(item) = p.props.list
                && usize::from(item.level) == index
                && was.contains_key(&item.list)
            {
                paths.push(path);
            }
        }
    }
    for path in paths {
        let Some(p) = doc.paragraph_mut(&path) else {
            continue;
        };
        let Some(item) = p.props.list else { continue };
        if was.get(&item.list) == Some(&(p.props.indent_left, p.props.first_line)) {
            p.props.indent_left = new.indent_left;
            p.props.first_line = new.first_line;
        }
    }
    doc.renumber();
    Ok(true)
}

/// Whether [`super::change_level`] with `delta` (1 deeper, -1 shallower)
/// would move any item of the range.
pub fn can_change_level(doc: &Document, from: &Pos, to: &Pos, delta: i32) -> bool {
    let Some((f, t)) = ends(doc, from, to) else {
        return false;
    };
    paths_between(doc, &f.path, &t.path).iter().any(|path| {
        let Some(list) = doc.paragraph(path).and_then(|p| p.props.list) else {
            return false;
        };
        let deepest = doc
            .numbering
            .get(list.list)
            .map_or(0, |l| l.levels.len().saturating_sub(1))
            .min(LEVELS - 1) as i32;
        let level = (i32::from(list.level) + delta).clamp(0, deepest);
        level != i32::from(list.level)
    })
}

/// The heading style of each level: the paragraph styles Heading 1 to 9.
fn heading_styles(doc: &Document) -> Vec<Option<Arc<str>>> {
    (0..LEVELS)
        .map(|i| {
            let want = format!("heading {}", i + 1);
            doc.styles
                .styles
                .iter()
                .filter(|s| s.kind == StyleKind::Paragraph)
                .find(|s| {
                    s.id.eq_ignore_ascii_case(&format!("heading{}", i + 1))
                        || s.name.eq_ignore_ascii_case(&want)
                })
                .map(|s| s.id.clone())
        })
        .collect()
}

fn same_shape(a: &ListLevel, b: &ListLevel) -> bool {
    a.format == b.format
        && a.text == b.text
        && a.start == b.start
        && a.style == b.style
        && a.indent_left == b.indent_left
        && a.first_line == b.first_line
}

fn new_list(numbering: &mut Numbering, levels: Vec<ListLevel>) -> u32 {
    let id = numbering.lists.iter().map(|l| l.id).max().unwrap_or(0) + 1;
    let definition = numbering
        .lists
        .iter()
        .map(|l| l.definition)
        .max()
        .map_or(0, |d| d + 1);
    numbering.lists.push(List {
        id,
        definition,
        levels,
    });
    id
}

/// Put the paragraphs from `from` to `to` on a list of the shape `preset`
/// (see the module documentation). `Ok(true)` when anything changed;
/// `Ok(false)` for no paragraphs, and for a range already on a list of that
/// shape; `Err(NoHeadingStyles)` for the chapter preset in a document with
/// no heading styles.
pub fn apply_preset(
    doc: &mut Document,
    from: &Pos,
    to: &Pos,
    preset: MultilevelPreset,
) -> Result<bool, ListLevelError> {
    if preset == MultilevelPreset::Chapter {
        return apply_chapter(doc);
    }
    let Some((f, t)) = ends(doc, from, to) else {
        return Ok(false);
    };
    let paths = paths_between(doc, &f.path, &t.path);
    if paths.is_empty() {
        return Ok(false);
    }
    let levels: Vec<ListLevel> = (0..LEVELS).map(|i| preset_level(preset, i, None)).collect();
    let matches = |list: &List| {
        list.levels.len() == LEVELS
            && list
                .levels
                .iter()
                .zip(&levels)
                .all(|(a, b)| same_shape(a, b))
    };
    let of_shape = |doc: &Document, path: &Path| {
        doc.paragraph(path)
            .and_then(|p| p.props.list)
            .and_then(|r| doc.numbering.get(r.list))
            .filter(|l| matches(l))
            .map(|l| l.id)
    };
    // The list the range is on, or the paragraph before it.
    let inside = paths.iter().find_map(|p| of_shape(doc, p));
    let before = f
        .path
        .steps
        .last()
        .copied()
        .filter(|&i| i > 0)
        .and_then(|i| {
            let mut path = f.path.clone();
            *path.steps.last_mut()? = i - 1;
            of_shape(doc, &path)
        });
    let id = match inside.or(before) {
        Some(id) => id,
        None => new_list(Arc::make_mut(&mut doc.numbering), levels.clone()),
    };
    let mut changed = false;
    for path in &paths {
        let Some(p) = doc.paragraph(path) else {
            continue;
        };
        let level = p.props.list.map_or(0, |r| r.level).min(LEVELS as u8 - 1);
        let wanted = ListRef { list: id, level };
        let level_def = &levels[usize::from(level)];
        let (left, first) = (level_def.indent_left, level_def.first_line);
        if p.props.list == Some(wanted)
            && p.props.indent_left == left
            && p.props.first_line == first
        {
            continue;
        }
        if let Some(p) = doc.paragraph_mut(path) {
            p.props.list = Some(wanted);
            p.props.indent_left = left;
            p.props.first_line = first;
            changed = true;
        }
    }
    doc.renumber();
    Ok(changed)
}

fn apply_chapter(doc: &mut Document) -> Result<bool, ListLevelError> {
    let headings = heading_styles(doc);
    if headings.iter().all(Option::is_none) {
        return Err(ListLevelError::NoHeadingStyles);
    }
    let levels: Vec<ListLevel> = (0..LEVELS)
        .map(|i| preset_level(MultilevelPreset::Chapter, i, headings[i].clone()))
        .collect();
    let existing = doc
        .numbering
        .lists
        .iter()
        .find(|l| {
            l.levels.len() == LEVELS && l.levels.iter().zip(&levels).all(|(a, b)| same_shape(a, b))
        })
        .map(|l| l.id);
    let id = match existing {
        Some(id) => id,
        None => new_list(Arc::make_mut(&mut doc.numbering), levels.clone()),
    };
    let mut sheet = (*doc.styles).clone();
    let mut linked: HashMap<Arc<str>, (u8, (Twips, Twips))> = HashMap::new();
    let mut changed = existing.is_none();
    for (i, style) in headings.iter().enumerate() {
        let Some(style_id) = style else { continue };
        let Some(at) = sheet.styles.iter().position(|s| s.id == *style_id) else {
            continue;
        };
        let want = ListRef {
            list: id,
            level: i as u8,
        };
        let level = &levels[i];
        let s = &mut sheet.styles[at];
        let old = (s.para.indent_left, s.para.first_line);
        if s.para.list != Some(want) {
            changed = true;
        }
        s.para.list = Some(want);
        s.own_para.insert(ParaFields::NUM);
        if !s.own_para.contains(ParaFields::LEFT) && !s.own_para.contains(ParaFields::FIRST) {
            s.para.indent_left = level.indent_left;
            s.para.first_line = level.first_line;
        }
        linked.insert(style_id.clone(), (i as u8, old));
        record(
            &mut sheet,
            style_id,
            ParaFields::NUM,
            RunFields::NONE,
            false,
            false,
        );
    }
    // The paragraphs of the heading styles become items.
    let mut paths: Vec<(Path, u8, (Twips, Twips))> = Vec::new();
    for story in doc.all_stories() {
        for (path, p) in doc.paragraphs_in(story) {
            if let Some((level, old)) = p.props.style.as_ref().and_then(|s| linked.get(s)) {
                paths.push((path, *level, *old));
            }
        }
    }
    doc.styles = Arc::new(sheet);
    for (path, level, old) in paths {
        let want = ListRef { list: id, level };
        let (left, first) = (
            levels[usize::from(level)].indent_left,
            levels[usize::from(level)].first_line,
        );
        let Some(p) = doc.paragraph_mut(&path) else {
            continue;
        };
        if p.props.list != Some(want) {
            changed = true;
            p.props.list = Some(want);
        }
        if (p.props.indent_left, p.props.first_line) == old {
            p.props.indent_left = left;
            p.props.first_line = first;
        }
    }
    doc.renumber();
    Ok(changed)
}
