//! A toolbar wider than the window: which items stay in the bar, and how the
//! rest is laid out in the panel the "more" button opens.
//!
//! The bar itself is drawn by `ui/toolbar.slint`, which hides every item
//! whose right edge (`end`, handed over with each item) is past the room
//! there is. This module decides the same thing for the panel, in the same
//! arithmetic, and wraps the items the bar did not keep into rows. Everything
//! here is measured in logical pixels.

use crate::toolbar::{Command, Control, Item};

/// The space between two items of the bar (the bar's `spacing`).
pub const ITEM_GAP: f32 = 1.0;

/// The width of a separator.
pub const SEPARATOR_WIDTH: f32 = 9.0;

/// The space between two rows of the panel.
pub const ROW_GAP: f32 = 2.0;

/// What a slot of the bar is, for the rules about gaps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotKind {
    Item,
    Separator,
    Spacer,
}

/// One item of the bar, as far as its place goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    pub kind: SlotKind,
    pub width: f32,
}

/// The width an item takes in the bar: a square button is `button` wide
/// (the design system's control height), a field has its own width.
pub fn slot_of(item: &Item, button: f32) -> Slot {
    let (kind, width) = match &item.control {
        Control::Button(_) | Control::Letter(..) | Control::Swatch { .. } => {
            (SlotKind::Item, button)
        }
        Control::Select { width, .. } | Control::Value { width, .. } => (SlotKind::Item, *width),
        Control::Separator => (SlotKind::Separator, SEPARATOR_WIDTH),
        // A spacer takes what is left; it has no width of its own.
        Control::Spacer => (SlotKind::Spacer, 0.0),
    };
    Slot { kind, width }
}

/// The right edge of each slot, from the left end of the bar's content.
pub fn ends(slots: &[Slot]) -> Vec<f32> {
    let mut at = 0.0_f32;
    slots
        .iter()
        .enumerate()
        .map(|(index, slot)| {
            if index > 0 {
                at += ITEM_GAP;
            }
            at += slot.width;
            at
        })
        .collect()
}

/// The right edge the last item kept in the bar may have, `available` being
/// the width of the bar's content: the "more" button (`button` wide) and one
/// gap are kept free at the end. The window's drawing uses the same
/// expression.
pub fn limit(available: f32, button: f32) -> f32 {
    available - (button + ITEM_GAP)
}

/// Whether all items fit without the "more" button.
pub fn all_fit(ends: &[f32], available: f32) -> bool {
    ends.last().is_none_or(|end| *end <= available)
}

/// An item of the panel and where it goes in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// The index in the toolbar's items.
    pub index: usize,
    pub x: f32,
    pub y: f32,
    pub width: f32,
}

/// The panel's content.
#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    /// The index of the first item the bar does not show.
    pub first: usize,
    pub placed: Vec<Placed>,
    /// The height of the rows together.
    pub height: f32,
}

/// What the panel holds when the bar is `available` wide inside, `row` is
/// the width a panel row may have and `button` the height of a control.
/// `None` when everything fits in the bar.
///
/// The panel holds the items from the first whose edge is past the limit
/// on, without the spacer. A separator is dropped where it would start or
/// end a row or the panel. An item wider than a row stands alone in one.
pub fn panel(slots: &[Slot], available: f32, row: f32, button: f32) -> Option<Panel> {
    let ends = ends(slots);
    if all_fit(&ends, available) {
        return None;
    }
    let limit = limit(available, button);
    let first = ends
        .iter()
        .position(|end| *end > limit)
        .unwrap_or(slots.len());
    let stride = button + ROW_GAP;
    let mut placed: Vec<Placed> = Vec::new();
    let mut x = 0.0_f32;
    let mut line = 0_usize;
    let mut separators_at_start = true;
    for (index, slot) in slots.iter().enumerate().skip(first) {
        if slot.kind == SlotKind::Spacer {
            continue;
        }
        if slot.kind == SlotKind::Separator {
            // Not first in a row.
            if separators_at_start {
                continue;
            }
        }
        let wanted = if separators_at_start { 0.0 } else { ITEM_GAP };
        if !separators_at_start && x + wanted + slot.width > row {
            // A new row. A separator that would start it is left out.
            line += 1;
            x = 0.0;
            separators_at_start = true;
            if slot.kind == SlotKind::Separator {
                continue;
            }
        }
        let at = if separators_at_start {
            0.0
        } else {
            x + ITEM_GAP
        };
        placed.push(Placed {
            index,
            x: at,
            y: line as f32 * stride,
            width: slot.width,
        });
        x = at + slot.width;
        separators_at_start = false;
    }
    // No separator last in a row or in the panel.
    let mut kept: Vec<Placed> = Vec::with_capacity(placed.len());
    for (n, item) in placed.iter().enumerate() {
        let is_separator = slots[item.index].kind == SlotKind::Separator;
        let ends_row = placed
            .get(n + 1)
            .is_none_or(|next| (next.y - item.y).abs() > f32::EPSILON);
        if is_separator && ends_row {
            continue;
        }
        kept.push(*item);
    }
    let rows = kept
        .last()
        .map_or(0, |item| (item.y / stride).round() as usize + 1);
    let height = if rows == 0 {
        0.0
    } else {
        rows as f32 * stride - ROW_GAP
    };
    Some(Panel {
        first,
        placed: kept,
        height,
    })
}

impl Command {
    /// Whether the panel of the toolbar's "more" button stays open after
    /// this command: toggles (so that a few can be switched in a row), the
    /// buttons that step a value up or down, and the views. Every other
    /// command closes it (a list or a palette closes itself, and the panel
    /// stays).
    pub fn keeps_panel_open(self) -> bool {
        matches!(
            self,
            Command::Undo
                | Command::Redo
                | Command::ZoomOut
                | Command::ZoomIn
                | Command::FontSizeDown
                | Command::FontSizeUp
                | Command::DecimalMore
                | Command::DecimalLess
                | Command::Bold
                | Command::Italic
                | Command::Underline
                | Command::Strikethrough
                | Command::InlineCode
                | Command::AlignLeft
                | Command::AlignCenter
                | Command::AlignRight
                | Command::AlignJustify
                | Command::BulletList
                | Command::NumberedList
                | Command::Checklist
                | Command::Quote
                | Command::IndentMore
                | Command::IndentLess
                | Command::WrapText
                | Command::MergeCells
                | Command::Borders
                | Command::ViewSource
                | Command::ViewSplit
                | Command::ViewPreview
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::ZH_HANS;
    use crate::tabs::DocKind;
    use crate::toolbar::{ViewState, toolbar};

    const BUTTON: f32 = 28.0;

    fn item(width: f32) -> Slot {
        Slot {
            kind: SlotKind::Item,
            width,
        }
    }

    fn sep() -> Slot {
        Slot {
            kind: SlotKind::Separator,
            width: SEPARATOR_WIDTH,
        }
    }

    fn spacer() -> Slot {
        Slot {
            kind: SlotKind::Spacer,
            width: 0.0,
        }
    }

    #[test]
    fn edges_count_the_gaps_between_items() {
        let slots = [item(28.0), item(28.0), sep(), item(56.0)];
        assert_eq!(ends(&slots), vec![28.0, 57.0, 67.0, 124.0]);
        assert!(ends(&[]).is_empty());
        assert!(all_fit(&[], 0.0));
    }

    #[test]
    fn nothing_is_in_the_panel_while_everything_fits() {
        let slots = [item(28.0), item(28.0), spacer(), item(28.0)];
        let total = *ends(&slots).last().unwrap();
        assert_eq!(panel(&slots, total, 500.0, BUTTON), None);
        assert_eq!(panel(&slots, total + 100.0, 500.0, BUTTON), None);
        assert!(panel(&slots, total - 0.5, 500.0, BUTTON).is_some());
    }

    #[test]
    fn the_items_that_do_not_fit_go_to_the_panel_in_rows() {
        // Five buttons, a separator, three buttons; room for three buttons
        // and the "more" button.
        let mut slots = vec![item(28.0); 5];
        slots.push(sep());
        slots.extend(vec![item(28.0); 3]);
        let available = 3.0 * 28.0 + 2.0 + 28.0 + 1.0;
        let panel = panel(&slots, available, 100.0, BUTTON).unwrap();
        // The buttons end at 28, 57, 86, 115 and 144; the limit is 86.
        assert_eq!(panel.first, 3);
        let indices: Vec<usize> = panel.placed.iter().map(|p| p.index).collect();
        assert_eq!(indices, vec![3, 4, 5, 6, 7, 8]);
        for placed in &panel.placed {
            assert!(placed.x + placed.width <= 100.0 + 0.001, "{placed:?}");
        }
        let rows: std::collections::BTreeSet<i32> =
            panel.placed.iter().map(|p| p.y as i32).collect();
        assert!(rows.len() >= 2, "{rows:?}");
        assert!(panel.height >= BUTTON);
    }

    #[test]
    fn a_separator_never_starts_ends_or_stands_alone_in_the_panel() {
        // The first item that does not fit is a separator.
        let slots = [item(28.0), item(28.0), sep(), item(28.0), item(28.0)];
        let panel = panel(&slots, 28.0 + 1.0 + 28.0, 500.0, BUTTON).unwrap();
        let first_item = &panel.placed[0];
        assert_ne!(slots[first_item.index].kind, SlotKind::Separator);
        let last = panel.placed.last().unwrap();
        assert_ne!(slots[last.index].kind, SlotKind::Separator);
        // A separator between two kept items stays, in the same row.
        let slots = [item(28.0), item(28.0), item(28.0), sep(), item(28.0)];
        let panel = panel_for(&slots, 28.0, 500.0);
        assert!(
            panel
                .placed
                .iter()
                .any(|p| slots[p.index].kind == SlotKind::Separator)
        );
        // A row ends at the separator: the separator is dropped.
        let narrow = panel_for(&slots, 28.0, 3.0 * 28.0 + 2.0 * 1.0 + 9.0 / 2.0);
        assert!(
            narrow
                .placed
                .iter()
                .all(|p| slots[p.index].kind != SlotKind::Separator),
            "{narrow:?}"
        );
    }

    /// The panel when only one button fits in the bar.
    fn panel_for(slots: &[Slot], first_room: f32, row: f32) -> Panel {
        panel(slots, first_room + 1.0 + BUTTON, row, BUTTON).unwrap()
    }

    #[test]
    fn the_spacer_is_not_in_the_panel_and_a_wide_item_stands_alone() {
        let slots = [item(28.0), spacer(), item(132.0), item(28.0)];
        let panel = panel(&slots, 40.0, 100.0, BUTTON).unwrap();
        assert!(
            panel
                .placed
                .iter()
                .all(|p| slots[p.index].kind != SlotKind::Spacer)
        );
        let wide = panel.placed.iter().find(|p| p.index == 2).unwrap();
        assert_eq!(wide.x, 0.0);
        // The next button is in the row below.
        let next = panel.placed.iter().find(|p| p.index == 3).unwrap();
        assert!(next.y > wide.y);
    }

    #[test]
    fn a_hopelessly_narrow_window_does_not_panic() {
        let slots = [item(28.0), sep(), item(132.0), spacer(), item(56.0)];
        for available in [-50.0, 0.0, 1.0, 29.0] {
            for row in [-10.0, 0.0, 5.0] {
                let panel = panel(&slots, available, row, BUTTON).unwrap();
                assert!(panel.height >= 0.0);
                assert!(!panel.placed.is_empty());
            }
        }
        assert!(panel(&[], -5.0, 0.0, BUTTON).is_none());
    }

    #[test]
    fn every_toolbar_splits_without_losing_an_item() {
        for kind in DocKind::ALL {
            let items = toolbar(kind, ViewState::default(), &ZH_HANS);
            let slots: Vec<Slot> = items.iter().map(|item| slot_of(item, BUTTON)).collect();
            let total = *ends(&slots).last().unwrap();
            let mut available = total + 10.0;
            while available > 0.0 {
                let ends = ends(&slots);
                let limit = limit(available, BUTTON);
                match panel(&slots, available, (available + 24.0).max(40.0), BUTTON) {
                    None => assert!(all_fit(&ends, available)),
                    Some(panel) => {
                        // Bar and panel together hold every command item
                        // once; the bar keeps those within the limit.
                        let in_bar = (0..panel.first).filter(|i| slots[*i].kind == SlotKind::Item);
                        let in_panel = panel
                            .placed
                            .iter()
                            .filter(|p| slots[p.index].kind == SlotKind::Item);
                        let all = slots.iter().filter(|s| s.kind == SlotKind::Item).count();
                        assert_eq!(
                            in_bar.count() + in_panel.count(),
                            all,
                            "{kind:?} {available}"
                        );
                        assert!(ends[..panel.first].iter().all(|e| *e <= limit));
                        assert!(ends[panel.first] > limit);
                    }
                }
                available -= 7.0;
            }
        }
    }
}
