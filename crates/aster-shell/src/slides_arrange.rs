//! Groups and the order of shapes in a presentation, in the window: Group and
//! Ungroup (Cmd+Option+G and Cmd+Option+Shift+G), Bring Forward and Send
//! Backward next to Bring to Front and Send to Back, what the status bar
//! calls a selection with groups, and the pointer's cursors.
//!
//! The work is the view's (`SlideView::group`, `ungroup`, `order`). The Slide
//! menu's items 5 and 6 (to the front and the back) go through `order` too,
//! so that a group is moved as one. The items of this module are
//! `slide-command` codes 100 to 103: 100 group, 101 ungroup, 102 bring
//! forward, 103 send backward. They are enabled from `can_group`,
//! `can_ungroup` and `can_order`, and refused while an input method composes.

use aster_shell::i18n::Strings;
use aster_slides::{Object, Order};
use aster_surface::slide_view::{Cursor, SlideView};

use super::slides_ui::after_change;
use super::{AppWindow, Shell, i18n};

/// The `slide-command` codes of this module.
pub(crate) const GROUP: i32 = 100;
pub(crate) const UNGROUP: i32 = 101;
pub(crate) const FORWARD: i32 = 102;
pub(crate) const BACKWARD: i32 = 103;

/// Tell the menus what Group, Ungroup and the order items may do.
pub(crate) fn sync(ui: &AppWindow, view: &SlideView) {
    let idle = !view.is_composing();
    ui.set_slide_can_group(idle && view.can_group());
    ui.set_slide_can_ungroup(idle && view.can_ungroup());
    ui.set_slide_can_order(idle && view.can_order());
}

/// One of the items of this module. Returns whether `item` was one of them.
pub(crate) fn command(ui: &AppWindow, shell: &mut Shell, item: i32) -> bool {
    if !matches!(item, GROUP..=BACKWARD) {
        return false;
    }
    let Some(tab) = shell.active_slides() else {
        return true;
    };
    let view = &mut tab.view;
    if view.is_composing() {
        return true;
    }
    let done = match item {
        GROUP => view.group(),
        UNGROUP => view.ungroup(),
        FORWARD => view.order(Order::Forward),
        _ => view.order(Order::Backward),
    };
    if done {
        after_change(ui, shell);
    } else {
        super::writer_ui::sync_menu_marks(ui, true);
    }
    true
}

/// What the status bar calls a selection that holds a group: "Group" for one
/// group, "N objects selected" for several objects of which one is a group.
/// `None` when no group is selected (the caller's wording for shapes
/// applies).
pub(crate) fn objects_name(strings: &Strings, view: &SlideView) -> Option<String> {
    let objects = view.selected_objects();
    if !objects.iter().any(|o| matches!(o, Object::Group(_))) {
        return None;
    }
    if let [Object::Group(_)] = objects.as_slice() {
        return Some(strings.shape_group.to_owned());
    }
    Some(i18n::fill(
        strings.slide_objects_selected,
        "count",
        &objects.len().to_string(),
    ))
}

/// The number the window's `slide-cursor` property takes for a cursor of the
/// view (`app.slint` maps the numbers to the mouse cursors: 0 the arrow, 1
/// the text beam, 2 move, 3 and 4 the horizontal and vertical resize, 5 the
/// resize along the `\` diagonal, 6 along the `/` diagonal, 7 the open hand
/// for rotating: Slint has no rotation cursor, 8 the crosshair, 9 the arrow). A `match` with no fallback
/// arm: a cursor the view learns must be given a number here.
pub(crate) fn cursor_code(cursor: Cursor) -> i32 {
    match cursor {
        Cursor::Default => 0,
        Cursor::Text => 1,
        Cursor::Move => 2,
        Cursor::ResizeX | Cursor::GuideVertical => 3,
        Cursor::ResizeY | Cursor::GuideHorizontal => 4,
        Cursor::ResizeDown => 5,
        Cursor::ResizeUp => 6,
        // The crop handles of crop mode take the resize cursors' numbers
        // until the window has cursors of its own for them.
        Cursor::CropX => 3,
        Cursor::CropY => 4,
        Cursor::CropDown => 5,
        Cursor::CropUp => 6,
        Cursor::Rotate => 7,
        // An end of a connector shows the crosshair (8). The yellow adjust
        // handle shows the plain arrow (9, which the window maps to
        // `default`): the nearest Slint 1.19 has to PowerPoint's small
        // arrowhead, and it tells the handle from the move cursor of the
        // shape under it.
        Cursor::Connector => 8,
        Cursor::Adjust => 9,
    }
}

/// How many different numbers [`cursor_code`] gives (the cursors of
/// `app.slint`'s mapping).
#[cfg(test)]
pub(crate) const CURSORS: i32 = 10;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_cursor_has_its_own_number_below_the_count() {
        let all = [
            Cursor::Default,
            Cursor::Text,
            Cursor::Move,
            Cursor::ResizeX,
            Cursor::ResizeY,
            Cursor::ResizeDown,
            Cursor::ResizeUp,
            Cursor::Rotate,
            Cursor::Connector,
            Cursor::Adjust,
        ];
        let mut codes: Vec<i32> = all.into_iter().map(cursor_code).collect();
        codes.sort_unstable();
        assert_eq!(codes, (0..CURSORS).collect::<Vec<_>>());
    }
}
