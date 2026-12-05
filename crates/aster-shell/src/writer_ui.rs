//! The Word document tab in the window: keys, the pointer, scrolling, the
//! clipboard, saving, recovery records, the find bar with replace, the
//! outline in the sidebar and the status bar.
//!
//! The view itself is `aster_surface::doc_view`, and the tab around it is
//! `aster_shell::writer_tab`; this module turns what the window reports into
//! calls on them and keeps the window's chrome in step.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use aster_platform::dialogs::{self, FileType};
use aster_shell::change_names;
use aster_shell::dialog_forms;
use aster_shell::page_form::{self, PageForm};
use aster_shell::recovery::{Candidate, RecordInfo};
use aster_shell::review::Reviewer;
use aster_shell::tabs::TabId;
use aster_shell::writer_tab::{
    BORDER_WIDTH, DocNotice, DocPdf, DocSave, DocTab, PictureProblem, Place, SHADES, ShownComment,
    TableEdit, Written, find_position, read_picture,
};
use aster_storage::Contents;
use aster_surface::doc_view::{
    Align, BorderPreset, BorderScope, Break, Corner, DocCommand, Handle, Move, PageScope,
    PageSetup, PictureLayout, SectionBreak,
};
use aster_surface::doc_view::{CommentInfo, DocView};
use aster_writer::CellAlign;
use aster_writer::WrapText;
use slint::{ComponentHandle, SharedString, TimerMode};

use super::{
    AfterSave, AppWindow, CommentItem, Content, OutlineItem, Prompt, Shell, deliver, files, host,
    i18n, model, present, refresh_chrome, refresh_sidebar, refresh_status, refresh_tabs,
    refresh_toolbar, show_dialog, show_prompt, writer_borders, writer_dialogs, writer_lists,
    writer_marginal, writer_nav, writer_shapes, writer_styles,
};

/// How deep outline rows are indented at most, as levels.
const OUTLINE_INDENT: u8 = 8;

/// After the caret, the selection or the view moved: show it, and keep the
/// sidebar's outline marking the heading the caret is under.
pub(crate) fn after_move(ui: &AppWindow, shell: &mut Shell) {
    shell.wake_caret();
    forget_no_changes(ui, shell);
    sync_flags(ui, shell);
    sync_toolbar(ui, shell);
    sync_outline(ui, shell);
    present(ui, shell);
}

/// The status bar's "no tracked changes" (what Next Change said when there
/// were none) goes away at the next move or edit.
fn forget_no_changes(ui: &AppWindow, shell: &mut Shell) {
    let stale = shell.active_doc().is_some_and(|tab| {
        tab.notice
            .take_if(|n| {
                matches!(
                    n,
                    DocNotice::NoChanges
                        | DocNotice::Refused(_)
                        | DocNotice::PasteLeftOut(_)
                        | DocNotice::BookmarkMissing(_)
                )
            })
            .is_some()
    });
    if stale {
        refresh_status(ui, shell);
    }
}

/// Rebuild the toolbar only when what it shows has changed: the look of the
/// text at the caret, and whether undo and redo are possible.
fn sync_toolbar(ui: &AppWindow, shell: &mut Shell) {
    if let Some(tab) = shell.active_doc() {
        let now = (tab.look(), tab.view.can_undo(), tab.view.can_redo());
        if tab.shown_look.as_ref() != Some(&now) {
            tab.shown_look = Some(now);
            refresh_toolbar(ui, shell);
        }
    }
}

/// Write what the menus' check marks must show into the properties the
/// checkable items are bound to (see `mark-filter` in `ui/app.slint`): the
/// filter of a sheet, the markup, the comments panel and how the selected
/// picture sits. With `rebuild`, also replace the image the items' icons are
/// (`menu-epoch`) by one that differs from every earlier one, so that the
/// native menu builds the items anew and shows these marks even when no
/// `checked` differs from the last build. Called at the end of every
/// activation of such an item, whether or not its command did anything.
pub(crate) fn sync_menu_marks(ui: &AppWindow, rebuild: bool) {
    sync_format_marks(ui);
    ui.set_mark_filter(ui.get_sheet_filtered());
    ui.set_mark_markup(ui.get_doc_markup());
    ui.set_mark_comments(ui.get_comments_open());
    ui.set_mark_tracking(ui.get_doc_tracking());
    let valign = ui.get_doc_valign();
    ui.set_mark_valign_0(valign == 0);
    ui.set_mark_valign_1(valign == 1);
    ui.set_mark_valign_2(valign == 2);
    let shade = ui.get_doc_shade();
    ui.set_mark_shade_0(shade == 0);
    ui.set_mark_shade_1(shade == 1);
    ui.set_mark_shade_2(shade == 2);
    ui.set_mark_shade_3(shade == 3);
    ui.set_mark_shade_4(shade == 4);
    ui.set_mark_shade_5(shade == 5);
    ui.set_mark_shade_6(shade == 6);
    let borders = ui.get_doc_borders();
    ui.set_mark_border_0(borders & 1 != 0);
    ui.set_mark_border_1(borders & 2 != 0);
    ui.set_mark_border_2(borders & 4 != 0);
    ui.set_mark_border_3(borders & 8 != 0);
    let talign = ui.get_doc_talign();
    ui.set_mark_talign_0(talign == 0);
    ui.set_mark_talign_1(talign == 1);
    ui.set_mark_talign_2(talign == 2);
    ui.set_mark_fmarks(ui.get_doc_marks());
    writer_marginal::sync_marks(ui);
    writer_styles::sync_marks(ui);
    writer_lists::sync_marks(ui);
    writer_shapes::sync_marks(ui);
    super::slides_shapes::sync_marks(ui);
    super::slides_text::sync_marks(ui);
    super::slides_deck::sync_marks(ui);
    super::slides_anim::sync_marks(ui);
    super::slides_context::sync_marks(ui);
    let wrap = ui.get_doc_wrap();
    ui.set_mark_wrap_0(wrap == 0);
    ui.set_mark_wrap_1(wrap == 1);
    ui.set_mark_wrap_2(wrap == 2);
    ui.set_mark_wrap_3(wrap == 3);
    ui.set_mark_wrap_4(wrap == 4);
    ui.set_mark_wrap_5(wrap == 5);
    let side = ui.get_doc_wrap_side();
    ui.set_mark_side_0(side == 0);
    ui.set_mark_side_1(side == 1);
    ui.set_mark_side_2(side == 2);
    ui.set_mark_side_3(side == 3);
    if rebuild {
        thread_local! {
            static EPOCH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
        }
        let n = EPOCH.get().wrapping_add(1);
        EPOCH.set(n);
        // One transparent pixel whose colour counts the activations.
        let mut pixels = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(1, 1);
        let [r, g, b, _] = n.to_le_bytes();
        pixels.make_mut_slice()[0] = slint::Rgba8Pixel { r, g, b, a: 0 };
        ui.set_menu_epoch(slint::Image::from_rgba8(pixels));
    }
}

/// The check marks of the Format menu's character, list and heading items and
/// of the File menu's line endings: what the items showed before they were
/// made checkable, worked out from the same state (`formatting` and
/// `sheet-formatting` are the window's own conditions).
pub(crate) fn sync_format_marks(ui: &AppWindow) {
    let formatting = ui.get_formatting();
    let sheet = ui.get_sheet_formatting();
    ui.set_fmt_bold((formatting && ui.get_mark_bold()) || (sheet && ui.get_cell_bold()));
    ui.set_fmt_italic((formatting && ui.get_mark_italic()) || (sheet && ui.get_cell_italic()));
    ui.set_fmt_underline(sheet && ui.get_cell_underline());
    ui.set_fmt_strike((formatting && ui.get_mark_strike()) || (sheet && ui.get_cell_strike()));
    ui.set_fmt_super(ui.get_doc_super());
    ui.set_fmt_sub(ui.get_doc_sub());
    ui.set_fmt_code(formatting && ui.get_mark_code());
    let block = ui.get_mark_block();
    ui.set_fmt_bullet(formatting && block == 1);
    ui.set_fmt_numbered(formatting && block == 2);
    ui.set_fmt_task(formatting && block == 3);
    ui.set_fmt_quote(formatting && block == 4);
    let heading = ui.get_mark_heading();
    ui.set_fmt_heading_0(formatting && heading == 0);
    ui.set_fmt_heading_1(formatting && heading == 1);
    ui.set_fmt_heading_2(formatting && heading == 2);
    ui.set_fmt_heading_3(formatting && heading == 3);
    ui.set_fmt_heading_4(formatting && heading == 4);
    ui.set_fmt_heading_5(formatting && heading == 5);
    ui.set_fmt_heading_6(formatting && heading == 6);
    ui.set_fmt_lf(ui.get_editing() && !ui.get_format_crlf());
    ui.set_fmt_crlf(ui.get_editing() && ui.get_format_crlf());
}

/// The comments panel's close button.
pub(crate) fn close_comments(ui: &AppWindow) {
    ui.set_comments_open(false);
    sync_menu_marks(ui, true);
    ui.invoke_focus_document();
}

/// The pictures' wrap menu, in the order of the window's menu.
const WRAPS: [PictureLayout; 6] = [
    PictureLayout::Inline,
    PictureLayout::Square,
    PictureLayout::Tight,
    PictureLayout::TopAndBottom,
    PictureLayout::BehindText,
    PictureLayout::InFrontOfText,
];

/// Which side of a drawing the text goes on, in the order of the window's
/// menu.
const SIDES: [WrapText; 4] = [
    WrapText::BothSides,
    WrapText::Left,
    WrapText::Right,
    WrapText::Largest,
];

/// The comment the caret is in, for the Review menu: of the comments whose
/// text holds the caret (or the end of the selection) the innermost; for a
/// reply the thread's first comment is meant, as a reply goes to the thread.
/// `None` where the caret is in no comment's text.
pub(crate) fn comment_at_caret(view: &DocView, comments: &[CommentInfo]) -> Option<i64> {
    let at = view.caret()?;
    let mut found: Option<&CommentInfo> = None;
    for comment in comments {
        let Some((start, end)) = &comment.range else {
            continue;
        };
        if start.path.story != at.path.story || at < start || at > end {
            continue;
        }
        if found
            .and_then(|f| f.range.as_ref())
            .is_none_or(|(s, _)| s <= start)
        {
            found = Some(comment);
        }
    }
    found.map(|c| c.parent.unwrap_or(c.id))
}

/// Tell the window what the Word document in front allows, for its menus:
/// whether the caret is in a table (and which cell commands apply), where it
/// is, what is selected, and what there is to review. The status bar and
/// the comments panel follow.
pub(crate) fn sync_flags(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let Some(tab) = shell.active_doc() else {
        ui.set_in_table(false);
        ui.set_doc_story(0);
        ui.set_doc_can_merge(false);
        ui.set_doc_can_split(false);
        ui.set_doc_can_unmerge(false);
        ui.set_doc_wrap(-1);
        ui.set_doc_wrap_side(-1);
        ui.set_doc_picture(false);
        ui.set_doc_can_text_box(false);
        ui.set_doc_can_reply(false);
        ui.set_doc_thread(-1);
        ui.set_doc_markup(true);
        ui.set_doc_has_changes(false);
        ui.set_doc_has_comments(false);
        ui.set_doc_tracking(false);
        ui.set_doc_can_comment(false);
        ui.set_doc_can_page(false);
        ui.set_doc_can_section(false);
        ui.set_doc_has_break(false);
        ui.set_doc_can_endnote(false);
        ui.set_doc_can_cells(false);
        ui.set_doc_can_distribute_columns(false);
        ui.set_doc_can_distribute_rows(false);
        ui.set_doc_valign(-1);
        ui.set_doc_shade(-1);
        ui.set_doc_borders(0);
        ui.set_doc_talign(-1);
        ui.set_doc_marks(false);
        writer_marginal::clear(ui);
        writer_nav::clear(ui);
        writer_styles::clear(ui);
        writer_lists::clear(ui);
        writer_borders::clear(ui);
        writer_shapes::clear(ui);
        // The Shape menus are shared: a presentation in front writes them
        // again after this.
        if let Some(tab) = shell.active_slides() {
            super::slides_shapes::sync(ui, tab);
        }
        sync_menu_marks(ui, false);
        return;
    };
    let composing = tab.view.is_composing();
    let place = tab.place();
    let view = &tab.view;
    ui.set_in_table(!composing && view.in_table());
    ui.set_doc_story(match place {
        Place::Body => 0,
        Place::Header | Place::Footer => 1,
        Place::Footnote | Place::Endnote => 2,
        Place::TextBox => 3,
    });
    ui.set_doc_can_merge(view.can_merge_cells());
    ui.set_doc_can_split(view.can_split_cell(2, 1) || view.can_split_cell(1, 2));
    ui.set_doc_can_unmerge(view.can_unmerge_cell());
    let wrap = if composing {
        None
    } else {
        view.picture_layout()
    };
    ui.set_doc_wrap(wrap.map_or(-1, |layout| {
        WRAPS
            .iter()
            .position(|l| *l == layout)
            .map_or(-1, |i| i as i32)
    }));
    ui.set_doc_wrap_side(if composing {
        -1
    } else {
        view.wrap_side().map_or(-1, |side| {
            SIDES
                .iter()
                .position(|s| *s == side)
                .map_or(-1, |i| i as i32)
        })
    });
    ui.set_doc_picture(!composing && view.picture_crop().is_some());
    ui.set_doc_can_text_box(!composing && view.can_insert_text_box());
    let comments = view.comments();
    let at_caret = comment_at_caret(view, &comments);
    ui.set_doc_can_reply(!composing && at_caret.is_some_and(|id| view.can_reply_comment(id)));
    ui.set_doc_thread(match (composing, at_caret) {
        (false, Some(id)) => comments
            .iter()
            .find(|c| c.id == id)
            .map_or(-1, |c| i32::from(c.resolved)),
        _ => -1,
    });
    ui.set_doc_markup(view.show_markup());
    let has_changes = view.has_tracked_changes();
    ui.set_doc_has_changes(has_changes);
    ui.set_doc_has_comments(!comments.is_empty());
    let tracking = view.is_tracking();
    ui.set_doc_tracking(tracking);
    ui.set_doc_can_comment(!composing && view.can_add_comment());
    ui.set_doc_can_page(view.can_set_page_setup());
    ui.set_doc_can_section(view.can_insert_section_break());
    ui.set_doc_has_break(view.has_section_break());
    ui.set_doc_can_endnote(view.can_insert_endnote());
    let cells = view.can_style_cells();
    ui.set_doc_can_cells(cells);
    let (columns, rows) = super::writer_dialogs::can_distribute(view);
    ui.set_doc_can_distribute_columns(!composing && columns);
    ui.set_doc_can_distribute_rows(!composing && rows);
    let valign = if cells {
        view.cell_look()
            .and_then(|look| look.align)
            .map_or(-1, |align| match align {
                CellAlign::Top => 0,
                CellAlign::Center => 1,
                CellAlign::Bottom => 2,
            })
    } else {
        -1
    };
    ui.set_doc_valign(valign);
    // The check marks of the cell and table items: the shading (of the
    // menu's fills), the borders in place and how the table sits.
    let look = if cells { view.cell_look() } else { None };
    ui.set_doc_shade(look.as_ref().map_or(-1, |look| {
        match look.shading {
            Some(None) => 0,
            Some(Some(fill)) => SHADES
                .iter()
                .position(|shade| *shade == fill)
                .map_or(-1, |i| i as i32 + 1),
            None => -1,
        }
    }));
    ui.set_doc_borders(look.as_ref().map_or(0, |look| {
        let b = look.borders;
        i32::from(b.all)
            | i32::from(b.none) << 1
            | i32::from(b.outside) << 2
            | i32::from(b.inside) << 3
    }));
    ui.set_doc_talign(
        if cells {
            view.table_align().map(|align| match align {
                Align::Left => 0,
                Align::Center => 1,
                Align::Right => 2,
                _ => -1,
            })
        } else {
            None
        }
        .unwrap_or(-1),
    );
    ui.set_doc_marks(view.show_marks());
    writer_marginal::sync(ui, tab);
    writer_nav::sync(ui, tab);
    writer_styles::sync(ui, tab);
    writer_lists::sync(ui, strings, tab);
    writer_borders::sync(ui, tab);
    writer_shapes::sync(ui, tab);
    sync_menu_marks(ui, false);
    let boxed = selected_name(strings, view);
    let marginal = writer_marginal::shown_key(tab);
    // The tracked change the caret is on, named in the status bar. Looked for
    // only where the document has changes at all.
    let change = if has_changes {
        change_names::at_caret(strings, &tab.view)
    } else {
        None
    };
    let moved = tab.shown_place != place
        || tab.shown_tracking != tracking
        || tab.shown_box != boxed
        || tab.shown_marginal != marginal
        || tab.shown_change != change;
    tab.shown_place = place;
    tab.shown_tracking = tracking;
    tab.shown_box = boxed;
    tab.shown_marginal = marginal;
    tab.shown_change = change;
    if moved {
        refresh_status(ui, shell);
    }
    refresh_comments(ui, shell);
}

/// The comments panel's list, when the panel is open: left alone when it
/// has not changed, so that the list keeps its scroll.
fn refresh_comments(ui: &AppWindow, shell: &mut Shell) {
    if !ui.get_comments_open() {
        return;
    }
    let Some(tab) = shell.active_doc() else {
        return;
    };
    let rows: Vec<ShownComment> = tab
        .view
        .comments()
        .into_iter()
        .map(|c| ShownComment {
            current: tab.comment_current == Some(c.id),
            id: c.id,
            author: c.author,
            date: c.date.as_deref().map(short_date).unwrap_or_default(),
            text: c.text,
            color: c.color,
            can_edit: c.can_edit,
            can_delete: c.can_delete,
            parent: c.parent,
            resolved: c.resolved,
            can_reply: c.can_reply,
        })
        .collect();
    use slint::Model;
    let shown = ui.get_comments();
    if shown.row_count() == rows.len() {
        if rows == tab.comments_shown {
            return;
        }
        // Only the one the caret is in has changed: the rows stay, so that
        // the list keeps its scroll and shows the new current one.
        let same = rows.len() == tab.comments_shown.len()
            && rows.iter().zip(&tab.comments_shown).all(|(new, old)| {
                ShownComment {
                    current: old.current,
                    ..new.clone()
                } == *old
            });
        if same {
            for (index, (new, old)) in rows.iter().zip(&tab.comments_shown).enumerate() {
                if new.current != old.current
                    && let Some(mut item) = shown.row_data(index)
                {
                    item.current = new.current;
                    shown.set_row_data(index, item);
                }
            }
            tab.comments_shown = rows;
            return;
        }
    }
    let items: Vec<CommentItem> = rows
        .iter()
        .map(|row| CommentItem {
            author: row.author.as_str().into(),
            date: row.date.as_str().into(),
            text: row.text.as_str().into(),
            color: slint::Color::from_argb_u8(
                row.color[3],
                row.color[0],
                row.color[1],
                row.color[2],
            ),
            current: row.current,
            can_edit: row.can_edit,
            can_delete: row.can_delete,
            reply: row.parent.is_some(),
            resolved: row.resolved,
            can_reply: row.can_reply,
        })
        .collect();
    tab.comments_shown = rows;
    ui.set_comments(slint::ModelRc::new(slint::VecModel::from(items)));
}

/// A comment's date as the panel shows it: the day and the time, from the
/// file's `2024-05-01T09:30:00Z`; anything else the file has is kept as is.
fn short_date(date: &str) -> String {
    match date.split_once('T') {
        Some((day, time)) => format!("{day} {}", time.get(..5).unwrap_or(time)),
        None => date.to_owned(),
    }
}

/// How long typing has to pause before the words are counted again.
const COUNT_DELAY: Duration = Duration::from_millis(500);

/// After the document changed (or the caret moved by a key): the tab's
/// modified mark, the recovery record, the toolbar, the outline, the counts
/// and the picture.
pub(crate) fn after_edit(ui: &AppWindow, shell: &mut Shell) {
    shell.wake_caret();
    forget_no_changes(ui, shell);
    sync_flags(ui, shell);
    if shell.sync_modified() {
        refresh_tabs(ui, shell);
    }
    shell.sync_doc_records();
    sync_toolbar(ui, shell);
    sync_outline(ui, shell);
    schedule_count(ui, shell);
    refresh_find_bar(ui, shell);
    present(ui, shell);
}

/// Undo and redo are single steps, not typing: the words are counted at once
/// instead of after the pause, so that the status bar never shows the numbers
/// of the text before the step.
pub(crate) fn count_now(ui: &AppWindow, shell: &mut Shell) {
    if shell.active_doc().is_some_and(|tab| tab.recount()) {
        refresh_status(ui, shell);
    }
}

/// Count the words again once typing has paused.
fn schedule_count(ui: &AppWindow, shell: &mut Shell) {
    let Some(tab) = shell.active_doc() else {
        return;
    };
    tab.stats_due = true;
    let weak = ui.as_weak();
    shell
        .doc_count_timer
        .start(TimerMode::SingleShot, COUNT_DELAY, move || {
            if let Some(ui) = weak.upgrade() {
                deliver(
                    ui,
                    Box::new(|ui, shell| {
                        if shell.active_doc().is_some_and(|tab| tab.recount()) {
                            refresh_status(ui, shell);
                        }
                    }),
                );
            }
        });
}

/// A key in a Word document. Returns whether it was used.
pub(crate) fn key(
    ui: &AppWindow,
    shell: &mut Shell,
    text: &str,
    shift: bool,
    primary: bool,
    alt: bool,
) -> bool {
    use slint::platform::Key;

    if text == "\u{1b}" {
        // Esc closes the find bar, then clears the selection.
        let Some(tab) = shell.active_doc() else {
            return false;
        };
        if tab.find.open {
            tab.close_find();
            super::after_find(ui, shell, None);
            return true;
        }
        // With the caret in a text box: the box becomes the selected object
        // (typing or Enter goes back into its text); where that is not
        // possible, out of it, to just after where it is anchored.
        if tab.view.in_text_box().is_some()
            && (tab.view.select_text_box() || tab.view.leave_text_box())
        {
            after_move(ui, shell);
            return true;
        }
        // Out of a header, a footer or a footnote or endnote, back to the
        // body (just after the note's reference); a selection there is left
        // behind with it.
        if (tab.view.in_marginal() || tab.view.in_note().is_some()) && tab.view.leave_marginal() {
            after_move(ui, shell);
            return true;
        }
        if tab.view.has_selection() {
            tab.view.clear_selection();
            after_move(ui, shell);
            return true;
        }
        return false;
    }
    let mut chars = text.chars();
    let single = match (chars.next(), chars.next()) {
        (Some(c), None) => Some(c),
        _ => None,
    };
    let is = |key: Key| single == Some(char::from(key));
    // Control or Command with Home and End: the start and end of the document.
    let ends = if primary && is(Key::Home) {
        Some(Move::DocStart)
    } else if primary && is(Key::End) {
        Some(Move::DocEnd)
    } else {
        None
    };
    // Command and Return: a page break. Command with L, E, R, J: alignment
    // (Word's), when the menu did not take them.
    let aligned = if primary && !shift {
        match text {
            "l" | "L" => Some(Align::Left),
            "e" | "E" => Some(Align::Center),
            "r" | "R" => Some(Align::Right),
            "j" | "J" => Some(Align::Justify),
            _ => None,
        }
    } else {
        None
    };
    let Some(tab) = shell.active_doc() else {
        return false;
    };
    let used = if let Some(movement) = ends {
        tab.view.move_caret(movement, shift);
        true
    } else if let Some(align) = aligned {
        tab.view.command(DocCommand::Align(align));
        true
    } else if primary && is(Key::Return) {
        tab.view.insert_break(Break::Page);
        true
    } else if is(Key::Backspace) || is(Key::Delete) {
        let action = if is(Key::Backspace) {
            aster_surface::Action::Backspace
        } else {
            aster_surface::Action::Delete
        };
        tab.key_with(&action, alt, primary)
    } else {
        match host::decode_key(text, shift, primary, alt) {
            Some(action) => tab.key(&action),
            None => false,
        }
    };
    if used {
        after_edit(ui, shell);
    }
    used
}

/// The pointer went down on the pages (logical to physical already).
pub(crate) fn pointer_down(
    ui: &AppWindow,
    shell: &mut Shell,
    x: f64,
    y: f64,
    shift: bool,
    clicks: u8,
) {
    shell.doc_drag_at = None;
    shell.drag_timer.stop();
    let primary = ui.get_pointer_primary();
    let marking = ui.get_comments_open();
    if let Some(tab) = shell.active_doc() {
        tab.pointer_down_with(x, y, clicks.clamp(1, 3), shift, primary);
        // The panel marks the comment that was clicked, if the click was in
        // the text of one.
        tab.comment_current = if marking {
            tab.view.comment_at(x, y)
        } else {
            None
        };
    }
    refresh_status(ui, shell);
    after_move(ui, shell);
}

/// The pointer moved with the button down: the selection follows, and past
/// the top or bottom edge the window scrolls while the button is held.
pub(crate) fn pointer_drag(ui: &AppWindow, shell: &mut Shell, x: f64, y: f64) {
    // Shift as the last pointer event of the pages reported it.
    let shift = ui.get_drag_shift();
    let Some(tab) = shell.active_doc() else {
        return;
    };
    tab.pointer_drag(x, y, shift);
    let height = f64::from(tab.view.size().1);
    if y < 0.0 || y > height {
        shell.doc_drag_at = Some((x, y));
        if !shell.drag_timer.running() {
            let weak = ui.as_weak();
            shell
                .drag_timer
                .start(TimerMode::Repeated, Duration::from_millis(40), move || {
                    if let Some(ui) = weak.upgrade() {
                        deliver(ui, Box::new(drag_scroll));
                    }
                });
        }
    } else {
        shell.doc_drag_at = None;
        shell.drag_timer.stop();
    }
    after_move(ui, shell);
}

/// One step of scrolling while a selection is dragged past the edge.
fn drag_scroll(ui: &AppWindow, shell: &mut Shell) {
    let Some((x, y)) = shell.doc_drag_at else {
        shell.drag_timer.stop();
        return;
    };
    let Some(tab) = shell.active_doc() else {
        shell.doc_drag_at = None;
        shell.drag_timer.stop();
        return;
    };
    if tab.view.drag_scroll(x, y) {
        after_move(ui, shell);
    }
}

/// The button went up: a click on a link opens it.
pub(crate) fn pointer_up(ui: &AppWindow, shell: &mut Shell) {
    shell.doc_drag_at = None;
    shell.drag_timer.stop();
    let Some(tab) = shell.active_doc() else {
        return;
    };
    let resizing = tab.view.is_resizing();
    let link = tab.pointer_up();
    if resizing {
        // The resize is one step of undo, made now.
        after_edit(ui, shell);
    }
    let Some(url) = link else {
        return;
    };
    // A link to a place in the document (`#name`) goes to its bookmark; when
    // the document has none of that name, the status bar says so.
    if let Some(name) = url.strip_prefix('#') {
        let Some(tab) = shell.active_doc() else {
            return;
        };
        if tab.view.follow_internal_link(&url) {
            after_move(ui, shell);
        } else {
            tab.notice = Some(DocNotice::BookmarkMissing(name.to_owned()));
            refresh_status(ui, shell);
        }
        return;
    }
    // The same links as in the Markdown preview: web pages and e-mail only.
    let refused = match open_address(&url) {
        Ok(()) => false,
        Err(aster_platform::links::OpenError::Refused) => true,
        Err(err) => {
            eprintln!("aster-shell: {err}");
            false
        }
    };
    if let Some(tab) = shell.active_doc() {
        tab.link_refused = refused;
    }
    refresh_status(ui, shell);
}

/// The pointer moved over the pages without a button down: an I-beam over a
/// page, a hand over a link (cursors 4 and 5 in the window's numbers).
pub(crate) fn hover(ui: &AppWindow, shell: &mut Shell, x: f64, y: f64) {
    let primary = ui.get_pointer_primary();
    let Some(tab) = shell.active_doc() else {
        return;
    };
    let link = if tab.view.is_resizing() {
        None
    } else {
        tab.view.link_at(x, y)
    };
    // The hand only with the key that opens links held; the corners of a
    // selected picture show the shape of what dragging them does.
    let cursor = match tab.view.handle_at(x, y) {
        Some(Handle::Corner(Corner::TopLeft | Corner::BottomRight)) => 6,
        Some(Handle::Corner(Corner::TopRight | Corner::BottomLeft)) => 7,
        Some(Handle::ColumnBorder) => 1,
        Some(Handle::RowBorder) => 2,
        Some(Handle::Move) => 8,
        None if link.is_some() && primary => 5,
        None if tab.view.is_over_page(x, y) => 4,
        None => 0,
    };
    let hint_changed = tab.hover_link != link;
    // What a click on a link left in the status bar goes when the pointer
    // is over another link, or over none: the hint of the link under the
    // pointer replaces it.
    let mut stale = false;
    if let Some(DocNotice::BookmarkMissing(name)) = &tab.notice
        && link.as_deref().and_then(|l| l.strip_prefix('#')) != Some(name.as_str())
    {
        tab.notice = None;
        stale = true;
    }
    if hint_changed {
        stale |= std::mem::take(&mut tab.link_refused);
        tab.hover_link = link;
    }
    if cursor != ui.get_resize_cursor() {
        ui.set_resize_cursor(cursor);
    }
    if hint_changed || stale {
        refresh_status(ui, shell);
    }
}

/// Open a link's address: web pages and e-mail only, as in the Markdown
/// preview; `#name` (a bookmark of the document) goes nowhere yet. Returns
/// whether the address was refused.
pub(crate) fn open_address(url: &str) -> Result<(), aster_platform::links::OpenError> {
    if url.starts_with('#') {
        return Ok(());
    }
    aster_platform::links::open(url)
}

/// The wheel or trackpad, in physical pixels.
pub(crate) fn scrolled(ui: &AppWindow, shell: &mut Shell, dx: f64, dy: f64) {
    if shell.active_doc().is_some_and(|tab| tab.view.wheel(dx, dy)) {
        // The page moved under the pointer: what a click on a link said is
        // about a place that is no longer under it.
        if let Some(tab) = shell.active_doc() {
            let had = tab
                .notice
                .take_if(|n| matches!(n, DocNotice::BookmarkMissing(_)));
            let refused = std::mem::take(&mut tab.link_refused);
            // The link the hint was for is not necessarily under the pointer
            // now; the next move says.
            let hinted = tab.hover_link.take().is_some();
            if had.is_some() || refused || hinted {
                refresh_status(ui, shell);
            }
        }
        present(ui, shell);
    }
}

/// What may go on the clipboard: control and format characters that change
/// how text reads without being seen stay off it; tabs and line breaks stay.
fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| matches!(c, '\n' | '\t') || !aster_pdf::clean::is_unwanted(*c))
        .collect()
}

/// Copy: the selected text goes on the clipboard, and the formatted
/// paragraphs are kept here for pasting into a Writer document.
pub(crate) fn copy(ui: &AppWindow, shell: &mut Shell) {
    let from = shell.tabs.active_id();
    let Some(tab) = shell.active_doc() else {
        return;
    };
    if tab.view.is_composing() {
        return;
    }
    let text = clean(&tab.view.selected_text());
    let fragment = tab.view.selected_fragment();
    let Some(text) = clipboard_text(shell.language.strings(), text, fragment.is_some()) else {
        return;
    };
    shell.doc_clip = from
        .zip(fragment)
        .map(|(id, blocks)| (text.clone(), blocks, id));
    ui.invoke_copy_to_clipboard(text.into());
}

/// What goes on the system clipboard for a selection: its text, or when
/// the selection has none but still something to copy (a picture) a short
/// stand-in, so that other programs get something harmless and the
/// stored paragraphs are still recognised when pasting. `None` when there
/// is nothing to copy.
fn clipboard_text(
    strings: &'static i18n::Strings,
    text: String,
    has_fragment: bool,
) -> Option<String> {
    if !text.is_empty() {
        Some(text)
    } else if has_fragment {
        Some(strings.clipboard_picture.to_owned())
    } else {
        None
    }
}

/// Cut: copy, then take the selection out.
pub(crate) fn cut(ui: &AppWindow, shell: &mut Shell) {
    let from = shell.tabs.active_id();
    let Some(tab) = shell.active_doc() else {
        return;
    };
    if tab.view.is_composing() {
        return;
    }
    let Some((text, fragment)) = tab.view.cut() else {
        return;
    };
    let text = clipboard_text(shell.language.strings(), clean(&text), fragment.is_some());
    if let Some(text) = text {
        shell.doc_clip = from
            .zip(fragment)
            .map(|(id, blocks)| (text.clone(), blocks, id));
        ui.invoke_copy_to_clipboard(text.into());
    }
    after_edit(ui, shell);
}

/// Paste: the formatted paragraphs if the clipboard still holds the text
/// last copied from a Writer document, else the plain text.
pub(crate) fn paste(ui: &AppWindow, shell: &mut Shell) {
    // Everything waits for a composition to end.
    if shell
        .active_doc()
        .is_some_and(|tab| tab.view.is_composing())
    {
        return;
    }
    let text = ui.invoke_clipboard_text().to_string();
    if text.is_empty() {
        return;
    }
    let here = shell.tabs.active_id();
    // The fragment, and whether it came from another document: what only
    // exists as bytes of that file cannot be written here.
    let fragment = shell
        .doc_clip
        .as_ref()
        .filter(|(copied, _, _)| *copied == text)
        .map(|(_, blocks, from)| (blocks.clone(), Some(*from) != here));
    let Some(tab) = shell.active_doc() else {
        return;
    };
    let mut left_out = 0;
    let changed = match fragment {
        Some((blocks, false)) => tab.view.paste_fragment(&blocks),
        Some((blocks, true)) => {
            let (changed, count) = tab.view.paste_foreign_fragment(&blocks);
            left_out = count;
            changed
        }
        None => tab.view.paste_text(&text),
    };
    if changed {
        after_edit(ui, shell);
    }
    if left_out > 0
        && let Some(tab) = shell.active_doc()
    {
        tab.notice = Some(DocNotice::PasteLeftOut(left_out));
        refresh_status(ui, shell);
    }
}

/// Select all the text of the body.
pub(crate) fn select_all(ui: &AppWindow, shell: &mut Shell) {
    if shell.active_doc().is_some_and(|tab| tab.view.select_all()) {
        after_move(ui, shell);
    }
}

/// An entry chosen from a toolbar list.
pub(crate) fn option(
    ui: &AppWindow,
    shell: &mut Shell,
    command: aster_shell::toolbar::Command,
    index: usize,
) {
    if shell
        .active_doc()
        .is_some_and(|tab| tab.option(command, index))
    {
        after_edit(ui, shell);
    }
    ui.invoke_focus_document();
}

/// The Format menu's bold, italic, underline and strikethrough (0 to 3),
/// superscript and subscript (4 and 5).
pub(crate) fn format_menu(ui: &AppWindow, shell: &mut Shell, code: i32) {
    use aster_shell::toolbar::Command;
    if code == 4 || code == 5 {
        if shell
            .active_doc()
            .is_some_and(|tab| tab.run_position(code == 5))
        {
            after_edit(ui, shell);
        }
        return;
    }
    let command = match code {
        0 => Command::Bold,
        1 => Command::Italic,
        2 => Command::Underline,
        _ => Command::Strikethrough,
    };
    if shell.active_doc().is_some_and(|tab| tab.run(command)) {
        after_edit(ui, shell);
    }
}

/// What the status bar calls the object that is selected as one: a text
/// box, shape, line, group or chart.
fn selected_name(strings: &'static i18n::Strings, view: &DocView) -> Option<&'static str> {
    if view.selected_text_box().is_some() {
        return Some(strings.story_textbox);
    }
    view.selected_graphic()
        .map(|kind| writer_shapes::graphic_name(strings, kind))
}

/// The status bar's zoom, format and notice for a Word document.
pub(crate) fn status(ui: &AppWindow, strings: &'static i18n::Strings, tab: &DocTab) {
    ui.set_status_zoom(format!("{}%", tab.view.zoom_percent() as u32).into());
    ui.set_zoom_enabled(true);
    let format = tab
        .path
        .as_deref()
        .and_then(|p| p.extension())
        .and_then(|e| e.to_str())
        .map_or_else(|| "DOCX".to_owned(), str::to_ascii_uppercase);
    ui.set_status_format(format.into());
    // Where the caret is, when it is not in the body, and that changes are
    // being tracked.
    let marginal = writer_marginal::status_place(strings, tab);
    let place = match tab.place() {
        Place::Body => "",
        Place::Header | Place::Footer => marginal.as_deref().unwrap_or_default(),
        Place::Footnote => strings.story_footnote,
        Place::Endnote => strings.story_endnote,
        Place::TextBox => strings.story_textbox,
    };
    // A text box that is selected as an object.
    let boxed = selected_name(strings, &tab.view);
    let tracking = tab.view.is_tracking().then_some(strings.status_tracking);
    // Whose tracked change the caret is on, and what kind.
    let change = if tab.view.has_tracked_changes() {
        change_names::at_caret(strings, &tab.view)
    } else {
        None
    };
    let note: Vec<&str> = [
        Some(place).filter(|p| !p.is_empty()),
        boxed,
        tracking,
        change.as_deref(),
    ]
    .into_iter()
    .flatten()
    .collect();
    ui.set_status_note(note.join(" · ").into());
    ui.set_status_notice(if tab.link_refused {
        strings.notice_link_refused.into()
    } else if let Some(DocNotice::BookmarkMissing(name)) = &tab.notice {
        i18n::fill(strings.link_missing, "name", name).into()
    } else if let Some(DocNotice::NoChanges) = &tab.notice {
        strings.status_no_changes.into()
    } else if let Some(DocNotice::Refused(words)) = &tab.notice {
        words.as_str().into()
    } else if let Some(DocNotice::PasteLeftOut(count)) = &tab.notice {
        i18n::fill(strings.paste_left_out, "count", &count.to_string()).into()
    } else if writer_marginal::unlink_refused(tab) {
        strings.notice_unlink_refused.into()
    } else if let Some(address) = &tab.hover_link {
        link_hint_text(strings, &tab.view, address).into()
    } else {
        SharedString::new()
    });
}

/// What the status bar says over a link to `address`: how to follow it, and
/// for a link inside the document where it goes (a bookmark's name, the text
/// and page of a heading, or that the bookmark is not there).
pub(crate) fn link_hint_text(
    strings: &'static i18n::Strings,
    view: &aster_surface::doc_view::DocView,
    address: &str,
) -> String {
    use aster_surface::doc_view::LinkHint;
    let key = if cfg!(target_os = "macos") {
        "Cmd"
    } else {
        "Ctrl"
    };
    match view.link_hint(address) {
        LinkHint::Address(address) => i18n::fill(
            &i18n::fill(strings.link_follow, "key", key),
            "address",
            &address,
        ),
        LinkHint::Bookmark(name) => i18n::fill(
            &i18n::fill(strings.link_follow_bookmark, "key", key),
            "name",
            &name,
        ),
        LinkHint::Place { text, page: None } => i18n::fill(
            &i18n::fill(strings.link_follow_place, "key", key),
            "text",
            &text,
        ),
        LinkHint::Place {
            text,
            page: Some(page),
        } => i18n::fill(
            &i18n::fill(
                &i18n::fill(strings.link_follow_place_page, "key", key),
                "text",
                &text,
            ),
            "page",
            &page,
        ),
        LinkHint::Missing(name) => i18n::fill(strings.link_missing, "name", &name),
    }
}

/// The status bar's left side: the page, and the counts.
pub(crate) fn counts(ui: &AppWindow, strings: &'static i18n::Strings, tab: &DocTab) {
    use aster_shell::stats::group_digits;
    let (page, count) = tab.page_position();
    let position = i18n::fill(
        &i18n::fill(strings.pdf_page_position, "index", &group_digits(page)),
        "count",
        &group_digits(count),
    );
    let words = i18n::fill(strings.word_count, "count", &group_digits(tab.stats.words));
    let chars = i18n::fill(strings.char_count, "count", &group_digits(tab.stats.chars));
    ui.set_status_words(position.into());
    ui.set_status_chars(format!("{words} · {chars}").into());
    ui.set_status_ime(SharedString::new());
    ui.set_status_composing(false);
}

/// What the toolbar and status bar show of the page and zoom, if it changed
/// since they were last told.
pub(crate) fn follow_view(ui: &AppWindow, shell: &mut Shell) {
    let Some(tab) = shell.active_doc() else {
        return;
    };
    let shown = Some((tab.view.current_page(), tab.view.zoom_percent() as u32));
    if shown != shell.shown_doc {
        shell.shown_doc = shown;
        refresh_toolbar(ui, shell);
        refresh_status(ui, shell);
    }
}

// --- Outline ---

/// A heading as one line of the sidebar: objects and control characters
/// become spaces, runs of spaces one.
fn one_line(text: &str) -> String {
    let spaced: String = text
        .chars()
        .map(|c| {
            if c.is_control() || c == '\u{fffc}' {
                ' '
            } else {
                c
            }
        })
        .collect();
    spaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Show the outline of the Word document in front in the sidebar, the
/// heading the caret is under marked. False when the tab in front is not one.
pub(crate) fn refresh_outline(ui: &AppWindow, shell: &mut Shell) -> bool {
    let strings = shell.language.strings();
    let Some(tab) = shell.active_doc() else {
        return false;
    };
    let current = tab.outline_position();
    tab.outline_shown = current;
    tab.outline_rows = outline_rows(tab);
    let items: Vec<OutlineItem> = tab
        .view
        .outline()
        .iter()
        .enumerate()
        .map(|(index, entry)| OutlineItem {
            level: i32::from(entry.level.min(OUTLINE_INDENT)) + 1,
            text: one_line(&entry.text).into(),
            current: Some(index) == current,
            expandable: false,
            expanded: false,
        })
        .collect();
    let hint = if items.is_empty() {
        strings.doc_outline_none
    } else {
        ""
    };
    ui.set_outline_pdf(false);
    ui.set_has_outline(true);
    ui.set_outline_hint(hint.into());
    ui.set_outline(model(items));
    true
}

/// The headings as the sidebar shows them.
fn outline_rows(tab: &DocTab) -> Vec<(u8, String)> {
    tab.view
        .outline()
        .iter()
        .map(|entry| (entry.level, one_line(&entry.text)))
        .collect()
}

/// Mark another heading when the caret moved under one, and list the
/// headings again when they changed.
fn sync_outline(ui: &AppWindow, shell: &mut Shell) {
    let Some(tab) = shell.active_doc() else {
        return;
    };
    if tab.outline_position() != tab.outline_shown || outline_rows(tab) != tab.outline_rows {
        refresh_outline(ui, shell);
    }
}

/// A heading of the outline was clicked: the caret goes there.
pub(crate) fn outline_clicked(ui: &AppWindow, shell: &mut Shell, index: i32) {
    let Some(tab) = shell.active_doc() else {
        return;
    };
    let Some(pos) = usize::try_from(index)
        .ok()
        .and_then(|index| tab.view.outline().get(index))
        .map(|entry| entry.pos.clone())
    else {
        return;
    };
    tab.view.go_to(&pos);
    after_move(ui, shell);
}

// --- Find ---

/// The find bar of the tab in front, for `refresh_find`. False when the tab
/// in front is not a Word document.
pub(crate) fn refresh_find_bar(ui: &AppWindow, shell: &mut Shell) -> bool {
    let strings = shell.language.strings();
    let Some(tab) = shell.active_doc() else {
        return false;
    };
    let find = &tab.find;
    ui.set_find_open(find.open);
    ui.set_find_replace(find.replace_open);
    ui.set_find_case(find.query.case_sensitive);
    ui.set_find_whole(find.query.whole_word);
    ui.set_find_regex(false);
    ui.set_find_error(false);
    ui.set_find_busy(false);
    ui.set_find_position(find_position(strings, tab).into());
    if ui.get_find_query().as_str() != find.query.pattern {
        ui.set_find_query(find.query.pattern.as_str().into());
    }
    if ui.get_find_replacement().as_str() != find.replacement {
        ui.set_find_replacement(find.replacement.as_str().into());
    }
    true
}

/// Find bar actions on the Word document in front.
pub(crate) enum FindAction {
    Open,
    /// The bar with its replace row.
    OpenReplace,
    Replacement(String),
    ReplaceOne,
    ReplaceAll,
    /// The first line of the selection becomes the query.
    OpenWithSelection,
    Query(String),
    ToggleCase,
    ToggleWholeWord,
    Step(bool),
    Close,
}

/// Carry out a find bar action. False when the tab in front is not a Word
/// document (nothing was done).
pub(crate) fn find(ui: &AppWindow, shell: &mut Shell, action: FindAction) -> bool {
    let Some(tab) = shell.active_doc() else {
        return false;
    };
    match action {
        FindAction::Open => tab.open_find(),
        FindAction::OpenReplace => {
            tab.open_find();
            tab.find.replace_open = true;
        }
        FindAction::Replacement(text) => tab.find.replacement = text,
        FindAction::ReplaceOne => {
            if tab.view.is_composing() {
                return true;
            }
            let with = tab.find.replacement.clone();
            tab.view.replace_current(&with);
            after_edit(ui, shell);
            return true;
        }
        FindAction::ReplaceAll => {
            if tab.view.is_composing() {
                return true;
            }
            let with = tab.find.replacement.clone();
            tab.view.replace_all(&with);
            after_edit(ui, shell);
            return true;
        }
        FindAction::OpenWithSelection => {
            let text = tab.view.selected_text();
            tab.open_find();
            if let Some(line) = text.lines().map(str::trim).find(|line| !line.is_empty()) {
                tab.set_query(line.to_owned());
            }
        }
        FindAction::Query(text) => tab.set_query(text),
        FindAction::ToggleCase => tab.toggle_match_case(),
        FindAction::ToggleWholeWord => tab.toggle_whole_word(),
        FindAction::Step(forward) => {
            tab.find_step(forward);
        }
        FindAction::Close => tab.close_find(),
    }
    sync_outline(ui, shell);
    super::after_find(ui, shell, None);
    true
}

// --- Tables, links, pictures and the Format menu ---

/// The Format menu's codes (see `format` in `ui/app.slint`) for a Word
/// document: 8 link, 9 picture, 10 table, 14 footnote, 15 endnote, 16 a
/// column break, 30 to 35 and 39 the table's rows, columns and the table
/// itself, 40 and 41 the header and footer, 42 back to the body, 43 a page
/// number, 44 to 46 merging, splitting and unmerging cells, 50 to 55 the
/// picture's wrap (in the order of [`WRAPS`]), 56 to 59 the side the text
/// goes on (in the order of [`SIDES`]), 17 a new text box, 18 the crop
/// dialog, 60 to 63 a section break (in
/// the order of [`SECTIONS`]), 64 taking the section break out, 65 the
/// paragraph dialog, 66 the font dialog, 67 formatting marks on or off, 70 to 76 the cells' shading (none, then
/// [`SHADES`]), 80 to 83 their borders (all, none, outside, inside), 90 to
/// 92 their vertical alignment (top, centre, bottom), 100 to 102 the table's
/// alignment (left, centre, right), 103 and 104 even columns and rows, 105
/// the borders and shading dialog, 106 the row height and column width
/// dialog.
pub(crate) fn format(ui: &AppWindow, shell: &mut Shell, code: i32) {
    let edit = match code {
        8 => return open_link_dialog(ui, shell),
        9 => return insert_picture(ui, shell),
        10 => return open_table_dialog(ui, shell),
        17 => return insert_text_box(ui, shell),
        18 => return writer_dialogs::open_crop(ui, shell),
        14..=16 | 40..=43 | 50..=59 | 60..=64 => {
            return story_or_picture(ui, shell, code);
        }
        110..=114 => return writer_marginal::command(ui, shell, code),
        115..=117 => return writer_marginal::page_item(ui, shell, code),
        118..=121 => return writer_nav::toc_command(ui, shell, code),
        122 => return writer_nav::open_bookmarks(ui, shell),
        123..=143 => return writer_styles::command(ui, shell, code),
        202..=258 => return writer_lists::command(ui, shell, code),
        144 => return writer_borders::open(ui, shell),
        145..=201 => return writer_shapes::command(ui, shell, code),
        65 => return writer_dialogs::open_paragraph(ui, shell),
        66 => return writer_dialogs::open_font(ui, shell),
        67 => return writer_dialogs::toggle_marks(ui, shell),
        100..=104 => return writer_dialogs::table_command(ui, shell, code),
        105 => return writer_dialogs::open_borders(ui, shell),
        106 => return writer_dialogs::open_sizes(ui, shell),
        70..=76 | 80..=83 | 90..=92 => return cell_look(ui, shell, code),
        45 => return open_split_dialog(ui, shell),
        44 => TableEdit::MergeCells,
        46 => TableEdit::UnmergeCell,
        30 => TableEdit::RowAbove,
        31 => TableEdit::RowBelow,
        32 => TableEdit::ColumnLeft,
        33 => TableEdit::ColumnRight,
        34 => TableEdit::DeleteRow,
        35 => TableEdit::DeleteColumn,
        39 => TableEdit::DeleteTable,
        _ => return,
    };
    if shell.active_doc().is_some_and(|tab| tab.edit_table(edit)) {
        after_edit(ui, shell);
    }
}

/// Where a section break starts the next section, in the order of the
/// Format menu's items (codes 60 to 63).
const SECTIONS: [SectionBreak; 4] = [
    SectionBreak::NextPage,
    SectionBreak::Continuous,
    SectionBreak::EvenPage,
    SectionBreak::OddPage,
];

/// The menu's commands for headers, footers, notes, pictures and breaks. The view
/// refuses what does not apply where the caret is (and while an input
/// method composes), and nothing then changes.
fn story_or_picture(ui: &AppWindow, shell: &mut Shell, code: i32) {
    let Some(tab) = shell.active_doc() else {
        return;
    };
    let place = tab.place();
    let view = &mut tab.view;
    let (done, edits) = match code {
        14 => (view.insert_footnote(), true),
        15 => (view.insert_endnote(), true),
        // A column break is for the body, not for a note, a header or a box.
        16 if place != Place::Body => (false, false),
        16 => (view.insert_break(Break::Column), true),
        60..=63 => (
            view.insert_section_break(SECTIONS[(code - 60) as usize]),
            true,
        ),
        64 => (view.remove_section_break(), true),
        40 => (view.enter_header(), false),
        41 => (view.enter_footer(), false),
        42 => (view.leave_marginal(), false),
        // A page number makes no sense in a note.
        43 if matches!(place, Place::Footnote | Place::Endnote) => (false, false),
        43 => (view.insert_page_number(), true),
        56..=59 => (view.set_wrap_side(SIDES[(code - 56) as usize]), true),
        _ => {
            let layout = WRAPS[(code - 50) as usize];
            (view.set_picture_layout(layout), true)
        }
    };
    if done {
        if edits {
            after_edit(ui, shell);
        } else {
            after_move(ui, shell);
        }
    }
    ui.invoke_focus_document();
}

/// Insert a text box at the caret; the caret goes into it. The view refuses
/// where a box cannot be (not in the body, in a table cell, while composing).
fn insert_text_box(ui: &AppWindow, shell: &mut Shell) {
    if shell
        .active_doc()
        .is_some_and(|tab| tab.view.insert_text_box())
    {
        after_edit(ui, shell);
    }
    ui.invoke_focus_document();
}

/// Open the split cell dialog, two columns by one row to start with. Not
/// where the cell cannot be split at all.
fn open_split_dialog(ui: &AppWindow, shell: &mut Shell) {
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(Content::Doc(tab)) = shell.contents.get(&id) else {
        return;
    };
    if !(tab.view.can_split_cell(2, 1) || tab.view.can_split_cell(1, 2)) {
        return;
    }
    shell.doc_split_for = Some(id);
    ui.set_split_columns("2".into());
    ui.set_split_rows("1".into());
    ui.set_split_open(true);
}

/// OK in the split cell dialog. Numbers that are not whole numbers, or are
/// 0, and splits the table cannot take (it would get too large) keep the
/// dialog open.
pub(crate) fn accept_split(ui: &AppWindow, shell: &mut Shell) {
    let number = |text: SharedString| text.trim().parse::<usize>().ok().filter(|n| *n > 0);
    let (Some(rows), Some(columns)) = (number(ui.get_split_rows()), number(ui.get_split_columns()))
    else {
        return;
    };
    let Some(id) = shell.doc_split_for else {
        return;
    };
    let Some(tab) = shell.doc(id) else {
        return;
    };
    if !tab.view.can_split_cell(columns, rows) {
        return;
    }
    let done = tab.view.split_cell(columns, rows);
    shell.doc_split_for = None;
    ui.set_split_open(false);
    if done {
        after_edit(ui, shell);
    }
    ui.invoke_focus_document();
}

// --- Review ---

/// The Review menu (see `review` in `ui/app.slint`): 0 shows or hides the
/// markup, 1 and 2 step through the changes, 3 and 4 accept or reject the
/// changes at the selection, 5 and 6 all of them, 7 opens or closes the
/// comments panel, 8 switches the tracking of changes, 9 asks for a new
/// comment, 10 for the reviewer's name, 11 for an answer to the comment at the
/// caret, 12 marks its thread resolved or open again.
pub(crate) fn review(ui: &AppWindow, shell: &mut Shell, code: i32) {
    match code {
        9 => return new_comment(ui, shell),
        10 => return open_reviewer_dialog(ui, shell),
        11 => return reply_at_caret(ui, shell),
        12 => return resolve_at_caret(ui, shell),
        _ => {}
    }
    if code == 7 {
        ui.set_comments_open(!ui.get_comments_open());
        // The list is made when the panel opens.
        if let Some(tab) = shell.active_doc() {
            tab.comments_shown.clear();
        }
        sync_flags(ui, shell);
        ui.invoke_focus_document();
        return;
    }
    let Some(tab) = shell.active_doc() else {
        return;
    };
    let view = &mut tab.view;
    let (done, edits) = match code {
        0 => {
            let on = !view.show_markup();
            (view.set_show_markup(on), true)
        }
        1 => (view.previous_change(), false),
        2 => (view.next_change(), false),
        3 => (view.accept_changes(), true),
        4 => (view.reject_changes(), true),
        5 => (view.accept_all_changes(), true),
        6 => (view.reject_all_changes(), true),
        8 => {
            // Switching the recording on or off is an edit of the settings
            // only, and the view shows the caret after every edit: the page
            // stays where the reader has it.
            let on = !view.is_tracking();
            let (offset, _) = view.scroll_range();
            let done = view.set_tracking(on);
            view.set_scroll(offset);
            (done, true)
        }
        _ => return,
    };
    // Stepping to a change when the document has none says so.
    let none = !done && matches!(code, 1 | 2) && !view.is_composing() && view.changes().is_empty();
    if done {
        if edits {
            after_edit(ui, shell);
        } else {
            after_move(ui, shell);
        }
    } else if none {
        if let Some(tab) = shell.active_doc() {
            tab.notice = Some(DocNotice::NoChanges);
        }
        refresh_status(ui, shell);
    }
    ui.invoke_focus_document();
}

/// A click on an entry of the comments panel: the comment's text is
/// selected and shown, and the entry stays marked.
pub(crate) fn comment_clicked(ui: &AppWindow, shell: &mut Shell, index: i32) {
    let Some(tab) = shell.active_doc() else {
        return;
    };
    let Some(id) = usize::try_from(index)
        .ok()
        .and_then(|i| tab.comments_shown.get(i))
        .map(|row| row.id)
    else {
        return;
    };
    tab.comment_current = Some(id);
    tab.view.go_to_comment(id);
    after_move(ui, shell);
    ui.invoke_focus_document();
}

/// Ask for the text of a new comment on the selection (or the word at the
/// caret).
pub(crate) fn new_comment(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(tab) = shell.doc(id) else {
        return;
    };
    if tab.view.is_composing() || !tab.view.can_add_comment() {
        return;
    }
    show_prompt(
        ui,
        shell,
        Prompt::DocComment(id, None),
        strings.doc_comment_new.to_owned(),
        strings.doc_comment_label.to_owned(),
        String::new(),
    );
}

/// The comments panel's edit link of the row `index`: ask for its text
/// again.
pub(crate) fn comment_edit(ui: &AppWindow, shell: &mut Shell, index: i32) {
    let strings = shell.language.strings();
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(tab) = shell.doc(id) else {
        return;
    };
    let Some(comment) = usize::try_from(index)
        .ok()
        .and_then(|i| tab.comments_shown.get(i))
        .map(|row| row.id)
    else {
        return;
    };
    if !tab.view.can_edit_comment(comment) {
        return;
    }
    let Some(text) = tab
        .view
        .comments()
        .into_iter()
        .find(|c| c.id == comment)
        .map(|c| c.text)
    else {
        return;
    };
    show_prompt(
        ui,
        shell,
        Prompt::DocComment(id, Some(comment)),
        strings.doc_comment_edit.to_owned(),
        strings.doc_comment_label.to_owned(),
        text,
    );
}

/// OK in the comment question: a new comment on the selection (the panel
/// opens and marks it), or the text of the one `comment` names changed. An
/// empty text does nothing.
pub(crate) fn accept_comment(
    ui: &AppWindow,
    shell: &mut Shell,
    id: TabId,
    comment: Option<i64>,
    typed: &str,
) {
    let text = typed.trim_end();
    if text.trim().is_empty() {
        return;
    }
    let Some(tab) = shell.doc(id) else {
        return;
    };
    let done = match comment {
        None => match tab.view.add_comment(text) {
            Some(made) => {
                tab.comment_current = Some(made);
                // The list is made anew, with the new comment shown.
                tab.comments_shown.clear();
                ui.set_comments_open(true);
                sync_menu_marks(ui, true);
                true
            }
            None => false,
        },
        Some(comment) => tab.view.edit_comment(comment, text),
    };
    if done {
        after_edit(ui, shell);
    }
    ui.invoke_focus_document();
}

/// The comments panel's delete link of the row `index`: one step of undo.
pub(crate) fn comment_delete(ui: &AppWindow, shell: &mut Shell, index: i32) {
    let Some(tab) = shell.active_doc() else {
        return;
    };
    let Some(comment) = usize::try_from(index)
        .ok()
        .and_then(|i| tab.comments_shown.get(i))
        .map(|row| row.id)
    else {
        return;
    };
    if tab.view.delete_comment(comment) {
        if tab.comment_current == Some(comment) {
            tab.comment_current = None;
        }
        after_edit(ui, shell);
    }
    ui.invoke_focus_document();
}

/// The comments panel's reply link of the row `index`: ask for the answer.
pub(crate) fn comment_reply(ui: &AppWindow, shell: &mut Shell, index: i32) {
    let Some(tab) = shell.active_doc() else {
        return;
    };
    let Some(comment) = usize::try_from(index)
        .ok()
        .and_then(|i| tab.comments_shown.get(i))
        .map(|row| row.id)
    else {
        return;
    };
    ask_reply(ui, shell, comment);
}

/// The Review menu's reply item: the comment at the caret is answered.
fn reply_at_caret(ui: &AppWindow, shell: &mut Shell) {
    let Some(tab) = shell.active_doc() else {
        return;
    };
    let comments = tab.view.comments();
    let Some(comment) = comment_at_caret(&tab.view, &comments) else {
        return;
    };
    ask_reply(ui, shell, comment);
}

/// Ask for the text of an answer to the comment `comment`; nothing where it
/// cannot be answered.
fn ask_reply(ui: &AppWindow, shell: &mut Shell, comment: i64) {
    let strings = shell.language.strings();
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(tab) = shell.doc(id) else {
        return;
    };
    if !tab.view.can_reply_comment(comment) {
        return;
    }
    show_prompt(
        ui,
        shell,
        Prompt::DocReply(id, comment),
        strings.doc_comment_reply.to_owned(),
        strings.doc_comment_label.to_owned(),
        String::new(),
    );
}

/// OK in the answer question: the reply joins the thread (the panel opens
/// and marks it). An empty text does nothing.
pub(crate) fn accept_reply(
    ui: &AppWindow,
    shell: &mut Shell,
    id: TabId,
    comment: i64,
    typed: &str,
) {
    let text = typed.trim_end();
    if text.trim().is_empty() {
        return;
    }
    let Some(tab) = shell.doc(id) else {
        return;
    };
    if let Some(made) = tab.view.reply_comment(comment, text) {
        tab.comment_current = Some(made);
        tab.comments_shown.clear();
        ui.set_comments_open(true);
        sync_menu_marks(ui, true);
        after_edit(ui, shell);
    }
    ui.invoke_focus_document();
}

/// The comments panel's resolve link of the row `index`: its thread is
/// marked resolved, or open again when it was resolved.
pub(crate) fn comment_resolve(ui: &AppWindow, shell: &mut Shell, index: i32) {
    let Some(tab) = shell.active_doc() else {
        return;
    };
    let Some(comment) = usize::try_from(index)
        .ok()
        .and_then(|i| tab.comments_shown.get(i))
        .map(|row| row.id)
    else {
        return;
    };
    toggle_resolved(ui, shell, comment);
}

/// The Review menu's resolve item: the thread of the comment at the caret.
fn resolve_at_caret(ui: &AppWindow, shell: &mut Shell) {
    let Some(tab) = shell.active_doc() else {
        return;
    };
    let comments = tab.view.comments();
    let Some(comment) = comment_at_caret(&tab.view, &comments) else {
        return;
    };
    toggle_resolved(ui, shell, comment);
}

fn toggle_resolved(ui: &AppWindow, shell: &mut Shell, comment: i64) {
    let Some(tab) = shell.active_doc() else {
        return;
    };
    let resolved = tab
        .view
        .comments()
        .iter()
        .find(|c| c.id == comment)
        .is_some_and(|c| c.resolved);
    if tab.view.set_comment_resolved(comment, !resolved) {
        after_edit(ui, shell);
    }
    ui.invoke_focus_document();
}

/// Open the reviewer dialog on the name and initials as they are.
pub(crate) fn open_reviewer_dialog(ui: &AppWindow, shell: &mut Shell) {
    if shell.active_doc().is_none_or(|tab| tab.view.is_composing()) {
        return;
    }
    ui.set_reviewer_name(shell.reviewer.name.as_str().into());
    ui.set_reviewer_initials(shell.reviewer.initials.as_str().into());
    ui.set_reviewer_open(true);
}

/// OK in the reviewer dialog: the setting is kept for every Word document
/// and for the next start. Initials left empty are made from the name.
pub(crate) fn accept_reviewer(ui: &AppWindow, shell: &mut Shell) {
    let name = Reviewer::clean(ui.get_reviewer_name().as_str());
    let mut initials = Reviewer::clean(ui.get_reviewer_initials().as_str());
    if initials.is_empty() {
        initials = Reviewer::default_initials(&name);
    }
    ui.set_reviewer_open(false);
    shell.set_reviewer(Reviewer { name, initials });
    ui.invoke_focus_document();
}

// --- Cell looks ---

/// The cells' shading, borders and vertical alignment (Format codes 70 to
/// 76, 80 to 83 and 90 to 92). Borders are for the selected cells (or the
/// cell with the caret), half a point wide, in the text colour.
fn cell_look(ui: &AppWindow, shell: &mut Shell, code: i32) {
    let Some(tab) = shell.active_doc() else {
        return;
    };
    let view = &mut tab.view;
    let done = match code {
        70 => view.set_cell_shading(None),
        71..=76 => view.set_cell_shading(Some(SHADES[(code - 71) as usize])),
        80..=83 => {
            let preset = [
                BorderPreset::All,
                BorderPreset::None,
                BorderPreset::Outside,
                BorderPreset::Inside,
            ][(code - 80) as usize];
            view.set_cell_borders(BorderScope::Cells, preset, BORDER_WIDTH, None)
        }
        _ => view.set_cell_align(
            [CellAlign::Top, CellAlign::Center, CellAlign::Bottom][(code - 90) as usize],
        ),
    };
    if done {
        after_edit(ui, shell);
    }
    ui.invoke_focus_document();
}

// --- Page setup ---

/// What the page setup dialog was opened with.
pub(crate) struct PageDialogState {
    tab: TabId,
    /// The setup of the caret's section, as the dialog first showed it:
    /// what a field the user did not touch keeps.
    base: PageSetup,
    /// The caret's section.
    section: usize,
    /// For the whole document, not the caret's section.
    whole: bool,
}

/// The dialog's fields as the form of texts.
fn page_form_of(ui: &AppWindow) -> PageForm {
    PageForm {
        width: ui.get_page_width().to_string(),
        height: ui.get_page_height().to_string(),
        top: ui.get_page_top().to_string(),
        bottom: ui.get_page_bottom().to_string(),
        left: ui.get_page_left().to_string(),
        right: ui.get_page_right().to_string(),
        header: ui.get_page_header().to_string(),
        footer: ui.get_page_footer().to_string(),
        gutter: ui.get_page_gutter().to_string(),
        columns: ui.get_page_columns().to_string(),
        space: ui.get_page_space().to_string(),
        separator: ui.get_page_separator() == 1,
        mirror: ui.get_page_mirror() == 1,
        gutter_at_top: ui.get_page_gutter_top() == 1,
    }
}

fn set_page_form(ui: &AppWindow, form: &PageForm) {
    ui.set_page_width(form.width.as_str().into());
    ui.set_page_height(form.height.as_str().into());
    ui.set_page_top(form.top.as_str().into());
    ui.set_page_bottom(form.bottom.as_str().into());
    ui.set_page_left(form.left.as_str().into());
    ui.set_page_right(form.right.as_str().into());
    ui.set_page_header(form.header.as_str().into());
    ui.set_page_footer(form.footer.as_str().into());
    ui.set_page_gutter(form.gutter.as_str().into());
    ui.set_page_columns(form.columns.as_str().into());
    ui.set_page_space(form.space.as_str().into());
    ui.set_page_separator(i32::from(form.separator));
    ui.set_page_mirror(i32::from(form.mirror));
    ui.set_page_gutter_top(i32::from(form.gutter_at_top));
}

/// Open the page setup dialog on the setup of the section with the caret.
pub(crate) fn open_page_dialog(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(tab) = shell.doc(id) else {
        return;
    };
    if !tab.view.can_set_page_setup() {
        return;
    }
    let (Some(section), Some(base)) = (tab.view.current_section(), tab.view.page_setup()) else {
        return;
    };
    let sections = tab.view.section_count();
    let form = PageForm::of(&base);
    ui.set_page_sections(sections > 1);
    ui.set_page_scope(0);
    let mut papers: Vec<SharedString> = page_form::PAPERS
        .iter()
        .map(|(name, ..)| SharedString::from(*name))
        .collect();
    papers.push(strings.page_custom.into());
    ui.set_page_papers(model(papers));
    ui.set_page_paper(page_form::paper_of(base.width, base.height) as i32);
    ui.set_page_landscape(page_form::is_landscape(&form));
    set_page_form(ui, &form);
    ui.set_page_problem(SharedString::new());
    shell.doc_page = Some(PageDialogState {
        tab: id,
        base,
        section,
        whole: false,
    });
    ui.set_page_open(true);
}

/// "This section" or "Whole document" chosen.
pub(crate) fn page_scope_chosen(ui: &AppWindow, shell: &mut Shell, index: i32) {
    if let Some(state) = &mut shell.doc_page {
        state.whole = index == 1;
        ui.set_page_scope(i32::from(state.whole));
    }
}

/// A paper chosen: its sides go in the fields the way the page is held
/// now; "custom" leaves the fields to be typed.
pub(crate) fn page_paper_chosen(ui: &AppWindow, shell: &mut Shell, index: i32) {
    if shell.doc_page.is_none() {
        return;
    }
    let Ok(index) = usize::try_from(index) else {
        return;
    };
    ui.set_page_paper(index.min(page_form::CUSTOM_PAPER) as i32);
    if let Some(form) = page_form::with_paper(&page_form_of(ui), index, ui.get_page_landscape()) {
        set_page_form(ui, &form);
    }
}

/// Portrait or landscape chosen: the sides of the paper swap and the
/// margins turn with the page.
pub(crate) fn page_orientation_chosen(ui: &AppWindow, shell: &mut Shell, landscape: bool) {
    let Some(state) = &shell.doc_page else {
        return;
    };
    let form = page_form::turned(&page_form_of(ui), &state.base, landscape);
    set_page_form(ui, &form);
    ui.set_page_landscape(landscape);
    page_size_edited(ui, shell);
}

/// A width or height was typed: the paper and the way up follow it.
pub(crate) fn page_size_edited(ui: &AppWindow, shell: &mut Shell) {
    if shell.doc_page.is_none() {
        return;
    }
    let form = page_form_of(ui);
    match (
        page_form::parse_cm(&form.width),
        page_form::parse_cm(&form.height),
    ) {
        (Some(w), Some(h)) => {
            ui.set_page_paper(page_form::paper_of(w, h) as i32);
            ui.set_page_landscape(w > h);
        }
        _ => ui.set_page_paper(page_form::CUSTOM_PAPER as i32),
    }
}

/// OK in the page setup dialog. A field that is not a number, or a setup
/// the model refuses, keeps the dialog open and says which field is wrong;
/// otherwise the setup is made, one step of undo.
pub(crate) fn accept_page(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let Some(state) = shell.doc_page.as_ref() else {
        return;
    };
    let (id, section, whole) = (state.tab, state.section, state.whole);
    let setup = match page_form_of(ui).to_setup(&state.base) {
        Ok(setup) => setup,
        Err(error) => {
            let mirror = ui.get_page_mirror() == 1;
            ui.set_page_problem(page_form::message_mirrored(strings, error, mirror).into());
            return;
        }
    };
    let scope = if whole {
        PageScope::Document
    } else {
        PageScope::Section(section)
    };
    let Some(tab) = shell.doc(id) else {
        ui.set_page_open(false);
        shell.doc_page = None;
        return;
    };
    match tab.view.set_page_setup(scope, setup) {
        Err(error) => {
            let error = page_form::FormError::Setup(error);
            ui.set_page_problem(page_form::message_for(strings, error, Some(&setup)).into());
        }
        Ok(changed) => {
            ui.set_page_open(false);
            shell.doc_page = None;
            if changed {
                after_edit(ui, shell);
            }
            ui.invoke_focus_document();
        }
    }
}

/// Whether the caret of the Word document in front is in a table.
pub(crate) fn in_table(shell: &mut Shell) -> bool {
    shell
        .active_doc()
        .is_some_and(|tab| !tab.view.is_composing() && tab.view.in_table())
}

/// Open the link dialog on the selection or the link around the caret: its
/// text and address as they are, or empty for a new link.
pub(crate) fn open_link_dialog(ui: &AppWindow, shell: &mut Shell) {
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(Content::Doc(tab)) = shell.contents.get(&id) else {
        return;
    };
    if tab.view.is_composing() {
        return;
    }
    let info = tab.link_info();
    let names: Vec<SharedString> = tab
        .view
        .bookmarks(false)
        .into_iter()
        .map(|bookmark| bookmark.name.into())
        .collect();
    shell.doc_link_for = Some(id);
    ui.set_link_bookmarks(model(names));
    ui.set_link_image(false);
    ui.set_link_label(info.text.into());
    ui.set_link_address(info.target.unwrap_or_default().into());
    ui.set_link_open(true);
}

/// OK in the link dialog of a Word document: the link is set (or taken off
/// when the address is empty), one step of undo. False when the dialog was
/// not for a Word document.
pub(crate) fn accept_link(ui: &AppWindow, shell: &mut Shell) -> bool {
    let Some(id) = shell.doc_link_for.take() else {
        return false;
    };
    ui.set_link_open(false);
    let text = ui.get_link_label().to_string();
    let address = ui.get_link_address().to_string();
    if let Some(tab) = shell.doc(id)
        && tab.edit_link(&text, &address)
    {
        after_edit(ui, shell);
    }
    ui.invoke_focus_document();
    true
}

/// Open the insert table dialog, three by three to start with.
pub(crate) fn open_table_dialog(ui: &AppWindow, shell: &mut Shell) {
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(Content::Doc(tab)) = shell.contents.get(&id) else {
        return;
    };
    if tab.view.is_composing() {
        return;
    }
    shell.doc_table_for = Some(id);
    ui.set_table_rows("3".into());
    ui.set_table_columns("3".into());
    ui.set_table_problem(SharedString::new());
    ui.set_table_open(true);
}

/// OK in the insert table dialog. Numbers that are not whole numbers, or
/// are 0, keep the dialog open and the dialog says so; larger ones than the
/// limits are cut to them.
pub(crate) fn accept_table(ui: &AppWindow, shell: &mut Shell) {
    let (rows, columns) = match dialog_forms::table_sides(
        shell.language.strings(),
        ui.get_table_rows().as_str(),
        ui.get_table_columns().as_str(),
        (
            dialog_forms::WRITER_MAX_ROWS,
            dialog_forms::WRITER_MAX_COLUMNS,
        ),
    ) {
        Ok(sides) => sides,
        Err(said) => {
            ui.set_table_problem(said.into());
            return;
        }
    };
    ui.set_table_problem(SharedString::new());
    ui.set_table_open(false);
    if let Some(id) = shell.doc_table_for.take()
        && let Some(tab) = shell.doc(id)
        && tab.insert_table(rows, columns)
    {
        after_edit(ui, shell);
    }
    ui.invoke_focus_document();
}

/// Ask for a picture file and put it in the document at the caret.
pub(crate) fn insert_picture(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    if !shell
        .active_doc()
        .is_some_and(|tab| !tab.view.is_composing())
    {
        return;
    }
    let weak = ui.as_weak();
    let _ = slint::spawn_local(async move {
        let types = [FileType {
            name: strings.file_type_picture,
            extensions: &["png", "jpg", "jpeg"],
        }];
        let Some(path) = dialogs::pick_file_to_open(strings.insert_picture_dialog, &types).await
        else {
            return;
        };
        // Read and measured on a worker thread: a photo can be large.
        std::thread::spawn(move || {
            let read = std::fs::read(&path)
                .map_err(|_| PictureProblem::NotAPicture)
                .and_then(|bytes| read_picture(&bytes).map(|size| (bytes, size)));
            let _ = weak.upgrade_in_event_loop(move |ui| {
                deliver(
                    ui,
                    Box::new(move |ui, shell| place_picture(ui, shell, id, &path, read)),
                );
            });
        });
    });
}

/// A picture file has been read: put it in the document, or say why not.
pub(crate) fn place_picture(
    ui: &AppWindow,
    shell: &mut Shell,
    id: TabId,
    path: &std::path::Path,
    read: Result<(Vec<u8>, (u32, u32)), PictureProblem>,
) {
    let strings = shell.language.strings();
    match read {
        Ok((bytes, size)) => {
            if let Some(tab) = shell.doc(id)
                && tab.insert_picture(bytes, size)
            {
                after_edit(ui, shell);
            }
        }
        Err(problem) => {
            let title = i18n::fill(strings.picture_failed, "name", &files::display_name(path));
            let body = match problem {
                PictureProblem::NotAPicture => strings.doc_picture_failed_body,
                PictureProblem::TooLarge => strings.picture_too_large_body,
            };
            show_dialog(ui, shell, 2, title, body.into());
        }
    }
}

// --- Export ---

/// File, Export as PDF for the Word document in front: ask where to, then
/// lay out and write on a worker thread, from a copy of the document taken
/// now. Errors are reported as the Markdown export reports them.
pub(crate) fn export_pdf(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some((existing, suggested)) = shell.save_target(id) else {
        return;
    };
    let title = shell
        .tabs
        .get(id)
        .map(|tab| tab.title.clone())
        .unwrap_or_default();
    let name = std::path::Path::new(&title)
        .file_stem()
        .map_or(title.clone(), |stem| stem.to_string_lossy().into_owned());
    let Some(Content::Doc(tab)) = shell.contents.get(&id) else {
        return;
    };
    let job = tab.pdf_job(&name);
    let suggested = existing.unwrap_or(suggested).with_extension("pdf");
    let weak = ui.as_weak();
    let _ = slint::spawn_local(async move {
        let types = [FileType {
            name: strings.file_type_pdf,
            extensions: &["pdf"],
        }];
        let Some(path) =
            dialogs::pick_file_to_save(strings.menu_export_pdf, &suggested, &types).await
        else {
            return;
        };
        // Laying out and writing a long document takes a moment.
        std::thread::spawn(move || {
            if let Err(err) = write_pdf(&job, &path) {
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    deliver(
                        ui,
                        Box::new(move |ui, shell| export_failed(ui, shell, &path, err)),
                    );
                });
            }
        });
    });
}

/// Lay the document out and write it as a PDF file at `path`.
pub(crate) fn write_pdf(job: &DocPdf, path: &std::path::Path) -> Result<(), String> {
    let bytes = job.bytes()?;
    aster_storage::write_atomically(path, &bytes).map_err(|err| err.to_string())
}

/// Tell the user that the export to `path` failed.
pub(crate) fn export_failed(
    ui: &AppWindow,
    shell: &mut Shell,
    path: &std::path::Path,
    err: String,
) {
    let strings = shell.language.strings();
    let title = i18n::fill(strings.export_failed, "name", &files::display_name(path));
    show_dialog(ui, shell, 2, title, err);
}

// --- Saving ---

pub(crate) fn start_save(
    ui: &AppWindow,
    shell: &mut Shell,
    id: TabId,
    path: PathBuf,
    after: AfterSave,
) {
    let Some(Content::Doc(tab)) = shell.contents.get_mut(&id) else {
        return;
    };
    let Some(job) = tab.begin_save() else {
        return;
    };
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let result = job.write(&path);
        let _ = weak.upgrade_in_event_loop(move |ui| {
            deliver(
                ui,
                Box::new(move |ui, shell| finish_save(ui, shell, id, job, path, result, after)),
            );
        });
    });
}

fn finish_save(
    ui: &AppWindow,
    shell: &mut Shell,
    id: TabId,
    job: DocSave,
    path: PathBuf,
    result: Result<Written, String>,
    after: AfterSave,
) {
    let ok = result.is_ok();
    let reason = result.as_ref().err().cloned();
    if let Some(Content::Doc(tab)) = shell.contents.get_mut(&id) {
        tab.finish_save(&job, &path, result.ok());
    }
    if ok {
        shell.tabs.rename(id, files::display_name(&path));
        shell.sync_modified();
        // Saved with nothing changed since: the record goes.
        shell.sync_doc_records();
        shell.remember_file(&path);
        refresh_sidebar(ui, shell);
        if after == AfterSave::CloseTab {
            shell.force_close(id);
            super::after_tab_change(ui, shell);
        } else {
            refresh_chrome(ui, shell);
            present(ui, shell);
        }
    } else {
        // Nothing was changed in the tab: the document is as it was, still
        // modified, and can be saved again.
        let strings = shell.language.strings();
        let title = i18n::fill(strings.save_failed, "name", &files::display_name(&path));
        show_dialog(ui, shell, 2, title, reason.unwrap_or_default());
        refresh_chrome(ui, shell);
    }
}

// --- Recovery records ---

impl Shell {
    /// What the recovery record of a document says about it.
    fn doc_record_info(&self, id: TabId, tab: &DocTab) -> RecordInfo {
        RecordInfo {
            title: self
                .tabs
                .get(id)
                .map(|tab| tab.title.clone())
                .unwrap_or_default(),
            path: tab.path.clone(),
            format: aster_markdown::TextFormat::default(),
            disk: tab.disk,
            workbook: false,
            presentation: false,
            document: true,
            csv: None,
        }
    }

    /// Write each Word document with unsaved changes to its recovery record,
    /// as saving would write it (made on the writer thread), at most every
    /// few seconds; a record goes once its document has no unsaved changes.
    pub(crate) fn sync_doc_records(&mut self) {
        let ids: Vec<TabId> = self.contents.keys().copied().collect();
        for id in ids {
            let Some(Content::Doc(tab)) = self.contents.get(&id) else {
                continue;
            };
            let info = self.doc_record_info(id, tab);
            let Some(writer) = &self.writer else {
                return;
            };
            let Some(Content::Doc(tab)) = self.contents.get_mut(&id) else {
                continue;
            };
            if !tab.is_modified() {
                if let Some(key) = tab.record.take() {
                    writer.discard(key);
                }
                tab.recorded = None;
                continue;
            }
            let revision = tab.view.revision();
            let every = tab.record_every();
            match tab.recorded {
                Some((done, _)) if done == revision && tab.record.is_some() => continue,
                Some((_, at)) if at.elapsed() < every => continue,
                _ => {}
            }
            let contents = Contents::maybe(tab.snapshot());
            match tab.record {
                Some(key) => {
                    let meta = info.to_meta();
                    let remove = RecordInfo::optional_keys()
                        .into_iter()
                        .filter(|optional| !meta.iter().any(|(key, _)| key == optional))
                        .collect();
                    writer.set_meta(key, meta, remove);
                    writer.checkpoint(key, contents);
                }
                None => {
                    let key = self.next_key;
                    self.next_key += 1;
                    writer.open(key, info.to_meta(), contents);
                    tab.record = Some(key);
                }
            }
            tab.recorded = Some((revision, std::time::Instant::now()));
        }
    }

    /// Bring back a Word document from its record: the file as it was last
    /// written, in a tab of its own with unsaved changes, saving to the file
    /// it belongs to. The record is kept writing.
    pub(crate) fn restore_document(&mut self, candidate: Candidate) -> Option<TabId> {
        let Candidate {
            record,
            info: Some(info),
            workbook: Some(bytes),
            ..
        } = candidate
        else {
            return None;
        };
        let mut document = aster_ooxml::docx::read(bytes.clone()).ok()?;
        document.renumber();
        self.leave_active_document();
        let title = if info.title.is_empty() {
            info.path
                .as_deref()
                .map_or_else(String::new, files::display_name)
        } else {
            info.title.clone()
        };
        let id = self.tabs.open(aster_shell::tabs::DocKind::Writer, title);
        let source = Arc::new(bytes);
        let mut tab = DocTab::new(
            aster_surface::doc_view::DocView::new(document),
            source.clone(),
            info.path.clone(),
            &self.tokens,
        );
        tab.disk = info.disk;
        tab.mark_recovered();
        if let Some(writer) = &self.writer {
            let key = self.next_key;
            self.next_key += 1;
            writer.adopt(
                key,
                record,
                info.to_meta(),
                Contents::Bytes((*source).clone()),
            );
            tab.record = Some(key);
            tab.recorded = Some((tab.view.revision(), std::time::Instant::now()));
        }
        self.contents.insert(id, Content::Doc(Box::new(tab)));
        self.sync_modified();
        Some(id)
    }
}
