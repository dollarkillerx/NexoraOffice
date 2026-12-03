//! List kinds and the continuity of numbering.
//!
//! **Kinds.** [`ListKind`] names the shapes the bullets and numbering menus
//! offer. [`set_list_kind`] makes the selected paragraphs items of a list of
//! that kind, each at the level it was on (level 0 for a paragraph that was
//! no item); the other levels of such a list follow a default for the kind
//! (the cycle `•`, `◦`, `▪` for bullets and `1.`, `a.`, `i.` for the
//! numbers, as the toolbar's two buttons give; the other kinds have a cycle
//! of their own, see [`level_for`]). A list is found by its first level:
//! [`list_kind_at`] names the kind of the lists the paragraphs of a range
//! are items of, and says nothing for any other shape. The paragraphs of the
//! range join the list of the paragraph just before them where that is of
//! the kind (so that a numbered list goes on); otherwise a list of its own
//! is made. Paragraphs of the old list outside the range keep their look.
//!
//! **Numbering.** [`restart_numbering`] (the item starts again at 1, and the
//! items after it in the list follow), [`set_number_value`] (the item gets
//! this number, 1 to 32 767) and [`continue_numbering`] (the item and the
//! items after it go on counting the nearest earlier list of the same shape
//! and level) work on lists, not on text: a restart or a value is a new list
//! on the same definition with a start override at the level (`w:num` with
//! `w:lvlOverride` and `w:startOverride` when saved), and continuing puts
//! the items back on the earlier list. [`numbering_state`] says which of them
//! apply to an item.
//!
//! The items are those of one story, as numbering is counted per story.

use std::collections::HashMap;
use std::sync::Arc;

use crate::{
    Align, Document, ListLevel, ListRef, NumberFormat, Numbering, Path, Pos, RunPatch, StoryId,
    Suffix, Twips,
};

use super::{ends, paths_between};

/// The most a number can be set to.
pub const MAX_NUMBER: u32 = 32_767;

/// The shapes of lists the menus offer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ListKind {
    /// `•`
    Bullet,
    /// `○`
    HollowBullet,
    /// `■`
    SquareBullet,
    /// `–`
    DashBullet,
    /// `✓`
    CheckBullet,
    /// `1.`
    Number,
    /// `1)`
    NumberParen,
    /// `a.`
    LowerLetter,
    /// `A.`
    UpperLetter,
    /// `i.`
    LowerRoman,
    /// `I.`
    UpperRoman,
    /// `一、`
    ChineseNumber,
    /// `（一）`
    ChineseParen,
    /// `①`
    CircledNumber,
}

impl ListKind {
    pub const ALL: [ListKind; 14] = [
        ListKind::Bullet,
        ListKind::HollowBullet,
        ListKind::SquareBullet,
        ListKind::DashBullet,
        ListKind::CheckBullet,
        ListKind::Number,
        ListKind::NumberParen,
        ListKind::LowerLetter,
        ListKind::UpperLetter,
        ListKind::LowerRoman,
        ListKind::UpperRoman,
        ListKind::ChineseNumber,
        ListKind::ChineseParen,
        ListKind::CircledNumber,
    ];

    pub fn is_bullet(self) -> bool {
        matches!(
            self,
            ListKind::Bullet
                | ListKind::HollowBullet
                | ListKind::SquareBullet
                | ListKind::DashBullet
                | ListKind::CheckBullet
        )
    }

    /// The label of the first level, as the menu shows it.
    pub fn sample(self) -> &'static str {
        match self {
            ListKind::Bullet => "•",
            ListKind::HollowBullet => "○",
            ListKind::SquareBullet => "■",
            ListKind::DashBullet => "–",
            ListKind::CheckBullet => "✓",
            ListKind::Number => "1.",
            ListKind::NumberParen => "1)",
            ListKind::LowerLetter => "a.",
            ListKind::UpperLetter => "A.",
            ListKind::LowerRoman => "i.",
            ListKind::UpperRoman => "I.",
            ListKind::ChineseNumber => "一、",
            ListKind::ChineseParen => "（一）",
            ListKind::CircledNumber => "①",
        }
    }
}

/// The level `level` (0 to 8) of a list of `kind`: its format and text cycle
/// every three levels.
pub fn level_for(kind: ListKind, level: usize) -> ListLevel {
    let at = level % 3;
    let n = level + 1;
    let (format, text): (NumberFormat, String) = match kind {
        ListKind::Bullet => bullet(["•", "◦", "▪"][at]),
        ListKind::HollowBullet => bullet(["○", "▪", "•"][at]),
        ListKind::SquareBullet => bullet(["■", "○", "•"][at]),
        ListKind::DashBullet => bullet(["–", "•", "◦"][at]),
        ListKind::CheckBullet => bullet(["✓", "•", "◦"][at]),
        ListKind::Number => (
            [
                NumberFormat::Decimal,
                NumberFormat::LowerLetter,
                NumberFormat::LowerRoman,
            ][at]
                .clone(),
            format!("%{n}."),
        ),
        ListKind::NumberParen => (
            [
                NumberFormat::Decimal,
                NumberFormat::LowerLetter,
                NumberFormat::LowerRoman,
            ][at]
                .clone(),
            format!("%{n})"),
        ),
        ListKind::LowerLetter => (
            [
                NumberFormat::LowerLetter,
                NumberFormat::LowerRoman,
                NumberFormat::Decimal,
            ][at]
                .clone(),
            format!("%{n}."),
        ),
        ListKind::UpperLetter => (
            [
                NumberFormat::UpperLetter,
                NumberFormat::UpperRoman,
                NumberFormat::Decimal,
            ][at]
                .clone(),
            format!("%{n}."),
        ),
        ListKind::LowerRoman => (
            [
                NumberFormat::LowerRoman,
                NumberFormat::LowerLetter,
                NumberFormat::Decimal,
            ][at]
                .clone(),
            format!("%{n}."),
        ),
        ListKind::UpperRoman => (
            [
                NumberFormat::UpperRoman,
                NumberFormat::UpperLetter,
                NumberFormat::Decimal,
            ][at]
                .clone(),
            format!("%{n}."),
        ),
        ListKind::ChineseNumber => match at {
            0 => (NumberFormat::ChineseCounting, format!("%{n}、")),
            1 => (NumberFormat::ChineseCounting, format!("（%{n}）")),
            _ => (NumberFormat::Decimal, format!("%{n}.")),
        },
        ListKind::ChineseParen => match at {
            0 => (NumberFormat::ChineseCounting, format!("（%{n}）")),
            1 => (NumberFormat::Decimal, format!("%{n}、")),
            _ => (NumberFormat::LowerLetter, format!("%{n}.")),
        },
        ListKind::CircledNumber => match at {
            0 => (NumberFormat::DecimalEnclosedCircle, format!("%{n}")),
            1 => (NumberFormat::Decimal, format!("%{n}.")),
            _ => (NumberFormat::LowerLetter, format!("%{n}.")),
        },
    };
    ListLevel {
        format,
        text,
        start: 1,
        restart: None,
        suffix: Suffix::Tab,
        align: Align::Left,
        look: RunPatch::default(),
        indent_left: 720 + 360 * level as Twips,
        first_line: -360,
        legal: false,
        restart_after: None,
        style: None,
    }
}

fn bullet(text: &str) -> (NumberFormat, String) {
    (NumberFormat::Bullet, text.to_owned())
}

/// The kind of a list, by its first level; `None` for any other shape.
fn kind_of_list(list: &crate::List) -> Option<ListKind> {
    let first = list.levels.first()?;
    ListKind::ALL.into_iter().find(|&kind| {
        let level = level_for(kind, 0);
        level.format == first.format && level.text == first.text
    })
}

/// The kind of the lists the paragraphs from `from` to `to` are items of;
/// `None` where they are not all items of lists of one kind, and for lists
/// of another shape.
pub fn list_kind_at(doc: &Document, from: &Pos, to: &Pos) -> Option<ListKind> {
    let (f, t) = ends(doc, from, to)?;
    let mut found = None;
    for path in paths_between(doc, &f.path, &t.path) {
        let list = doc.paragraph(&path)?.props.list?;
        let kind = kind_of_list(doc.numbering.get(list.list)?)?;
        if found.is_some_and(|k| k != kind) {
            return None;
        }
        found = Some(kind);
    }
    found
}

fn new_list_of(numbering: &mut Numbering, kind: ListKind) -> u32 {
    let id = numbering.lists.iter().map(|l| l.id).max().unwrap_or(0) + 1;
    let definition = numbering
        .lists
        .iter()
        .map(|l| l.definition)
        .max()
        .map_or(0, |d| d + 1);
    numbering.lists.push(crate::List {
        id,
        definition,
        levels: (0..9).map(|level| level_for(kind, level)).collect(),
    });
    id
}

/// Make the paragraphs from `from` to `to` items of a list of `kind`, each
/// at the level it was on (see the module documentation). Returns whether
/// anything changed.
pub fn set_list_kind(doc: &mut Document, from: &Pos, to: &Pos, kind: ListKind) -> bool {
    let Some((f, t)) = ends(doc, from, to) else {
        return false;
    };
    let paths = paths_between(doc, &f.path, &t.path);
    if paths.is_empty() || list_kind_at(doc, from, to) == Some(kind) {
        return false;
    }
    let list_of = |doc: &Document, path: &Path| doc.paragraph(path).and_then(|p| p.props.list);
    let of_kind = |doc: &Document, list: Option<ListRef>| {
        list.and_then(|r| doc.numbering.get(r.list))
            .filter(|l| kind_of_list(l) == Some(kind))
            .map(|l| l.id)
    };
    // A list of the kind the range is already in, or the one before it.
    let inside = paths.iter().find_map(|p| of_kind(doc, list_of(doc, p)));
    let before = f
        .path
        .steps
        .last()
        .copied()
        .filter(|&i| i > 0)
        .and_then(|i| {
            let mut path = f.path.clone();
            *path.steps.last_mut()? = i - 1;
            of_kind(doc, list_of(doc, &path))
        });
    let id = match inside.or(before) {
        Some(id) => id,
        None => new_list_of(Arc::make_mut(&mut doc.numbering), kind),
    };
    let mut changed = false;
    for path in &paths {
        let Some(p) = doc.paragraph(path) else {
            continue;
        };
        let level = p.props.list.map_or(0, |r| r.level);
        let wanted = ListRef { list: id, level };
        let (left, first) = level_indents(doc, wanted);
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
    changed
}

fn level_indents(doc: &Document, list: ListRef) -> (Twips, Twips) {
    doc.numbering
        .get(list.list)
        .and_then(|l| l.levels.get(usize::from(list.level)))
        .map_or((0, 0), |level| (level.indent_left, level.first_line))
}

// ---------------------------------------------------------------------------
// Numbering
// ---------------------------------------------------------------------------

/// What the menu needs to know about the item at a place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NumberingState {
    /// The number the item has, for an item of a numbered list.
    pub number: Option<u32>,
    /// "Restart at 1" applies.
    pub can_restart: bool,
    /// "Continue numbering" applies.
    pub can_continue: bool,
    /// "Set numbering value" applies.
    pub can_set_value: bool,
}

/// The number each item of a numbered list has in `story`, as
/// [`crate::numbering::renumber`] counts them.
fn numbers(doc: &Document, story: StoryId) -> Vec<(Path, u32)> {
    let lists: HashMap<u32, &crate::List> = doc.numbering.lists.iter().map(|l| (l.id, l)).collect();
    let fallback = ListLevel::default();
    let mut counters: HashMap<u32, [Option<u32>; 9]> = HashMap::new();
    let mut restarted: std::collections::HashSet<(u32, usize)> = std::collections::HashSet::new();
    let mut out = Vec::new();
    for (path, p) in doc.paragraphs_in(story) {
        let Some(r) = p.props.list else { continue };
        let Some(list) = lists.get(&r.list) else {
            continue;
        };
        let level = usize::from(r.level).min(8);
        let state = counters.entry(list.definition).or_insert([None; 9]);
        let own = list.levels.get(level).unwrap_or(&fallback);
        let number = match own.restart {
            Some(restart) if restarted.insert((list.id, level)) => restart,
            _ => state[level].map_or(own.start, |n| n.saturating_add(1)),
        };
        state[level] = Some(number);
        crate::numbering::start_again(list, level, state);
        if !matches!(own.format, NumberFormat::Bullet | NumberFormat::None) {
            out.push((path, number));
        }
    }
    out
}

fn numbered_item(doc: &Document, at: &Pos) -> Option<(ListRef, u32)> {
    let r = doc.paragraph(&at.path)?.props.list?;
    let number = numbers(doc, at.path.story)
        .into_iter()
        .find(|(path, _)| *path == at.path)?
        .1;
    Some((r, number))
}

/// The nearest paragraph before `at` (in its story) on another list whose
/// level `level` looks the same as that of `list`, at that level.
fn earlier_list(doc: &Document, at: &Path, list: ListRef) -> Option<u32> {
    let own = doc.numbering.get(list.list)?;
    let level = own.levels.get(usize::from(list.level))?;
    let mut found = None;
    for (path, p) in doc.paragraphs_in(at.story) {
        if path >= *at {
            break;
        }
        let Some(r) = p.props.list else { continue };
        if r.list == list.list || r.level != list.level {
            continue;
        }
        let same = doc
            .numbering
            .get(r.list)
            .and_then(|l| l.levels.get(usize::from(r.level)))
            .is_some_and(|l| l.format == level.format && l.text == level.text);
        if same {
            found = Some(r.list);
        }
    }
    found
}

/// Which numbering commands apply to the paragraph at `at`.
pub fn numbering_state(doc: &Document, at: &Pos) -> NumberingState {
    let Some((r, number)) = numbered_item(doc, at) else {
        return NumberingState::default();
    };
    let can_continue = earlier_list(doc, &at.path, r).is_some_and(|earlier| {
        let own = doc.numbering.get(r.list);
        let other = doc.numbering.get(earlier);
        match (own, other) {
            (Some(own), Some(other)) => {
                own.definition != other.definition
                    || own
                        .levels
                        .get(usize::from(r.level))
                        .is_some_and(|l| l.restart.is_some())
            }
            _ => false,
        }
    });
    NumberingState {
        number: Some(number),
        can_restart: number != 1,
        can_continue,
        can_set_value: true,
    }
}

/// The item and the items of its list after it, in its story.
fn items_from(doc: &Document, at: &Path, list: u32) -> Vec<Path> {
    doc.paragraphs_in(at.story)
        .into_iter()
        .filter(|(path, p)| path >= at && p.props.list.is_some_and(|r| r.list == list))
        .map(|(path, _)| path)
        .collect()
}

fn move_items(doc: &mut Document, paths: &[Path], to: u32) {
    for path in paths {
        if let Some(p) = doc.paragraph_mut(path)
            && let Some(r) = p.props.list.as_mut()
        {
            r.list = to;
        }
    }
}

/// The paragraph at `at` is numbered `n` (1 to [`MAX_NUMBER`]); the items of
/// its list after it count on from there. A new list on the same definition
/// with a start override at the item's level takes the item and those items.
/// `false` where the paragraph is no item of a numbered list, `n` is out of
/// range, or the item already has that number.
pub fn set_number_value(doc: &mut Document, at: &Pos, n: u32) -> bool {
    if !(1..=MAX_NUMBER).contains(&n) {
        return false;
    }
    let Some((r, number)) = numbered_item(doc, at) else {
        return false;
    };
    if number == n {
        return false;
    }
    let Some(old) = doc.numbering.get(r.list).cloned() else {
        return false;
    };
    let items = items_from(doc, &at.path, r.list);
    let numbering = Arc::make_mut(&mut doc.numbering);
    let id = numbering.lists.iter().map(|l| l.id).max().unwrap_or(0) + 1;
    let mut made = old;
    made.id = id;
    for level in &mut made.levels {
        level.restart = None;
    }
    if let Some(level) = made.levels.get_mut(usize::from(r.level)) {
        level.restart = Some(n);
    }
    numbering.lists.push(made);
    move_items(doc, &items, id);
    doc.renumber();
    true
}

/// The item at `at` starts again at 1, and the items of its list after it
/// follow (see [`set_number_value`]).
pub fn restart_numbering(doc: &mut Document, at: &Pos) -> bool {
    set_number_value(doc, at, 1)
}

/// The item at `at` and the items of its list after it join the nearest
/// earlier list of the same shape and level in the story and go on counting
/// it. `false` where there is none, or the paragraph is no numbered item.
pub fn continue_numbering(doc: &mut Document, at: &Pos) -> bool {
    let Some((r, _)) = numbered_item(doc, at) else {
        return false;
    };
    let Some(earlier) = earlier_list(doc, &at.path, r) else {
        return false;
    };
    let items = items_from(doc, &at.path, r.list);
    move_items(doc, &items, earlier);
    doc.renumber();
    true
}
