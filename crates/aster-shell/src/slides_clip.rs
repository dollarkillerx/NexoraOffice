//! Copy, cut, paste and select all in a presentation: text when text is
//! selected, shapes otherwise, slides when the thumbnails have the focus.
//!
//! The view hands out a value for shapes ([`ShapeClip`]) and for a slide
//! ([`SlideClip`]); the shell keeps the last one, as it keeps Writer's
//! fragment, together with the text that went on the system clipboard with
//! it. A paste uses the value only while the system clipboard still holds
//! that text: after a copy in another program it is plain text again.
//!
//! The system clipboard gets the text of the shapes (one line per shape that
//! has text), or a short stand-in when they have none, so that another
//! program pastes something harmless and the stored value is still
//! recognised when pasting.
//!
//! Selected text is kept the same way (`TextClip`: the runs' formats, links
//! and the paragraphs' properties, in a shape or in a table cell). Copy and
//! cut put its plain text on the system clipboard as they always did; a paste
//! with a caret or a selection in text uses the clip while the clipboard still
//! holds that text (from one presentation into another too; the view drops what
//! only means something in the presentation it came from, a link to a slide),
//! else the plain text.
//!
//! Pasting plain text with no caret in text makes a text box with it: the
//! text box is one step of the history and the text another.
//!
//! With a range of table cells selected, Copy keeps the cells themselves
//! (`CellClip`: text, looks, merges) and puts their text on the system
//! clipboard (tabs between cells, line breaks between rows); Cut also clears
//! the cells; neither takes the table. A paste uses the kept cells while the
//! clipboard still holds that text: into the table with the caret or the
//! selection, from its first selected cell on (the table grows), or as a new
//! table when none is selected. Text with tabs or several lines pasted into a
//! table goes one field to a cell (`paste_cells_text`). A paste that cuts a
//! merged cell or makes the table too large is refused and the status bar
//! says so (`slides_cells::pasted`).

use aster_shell::i18n::Strings;
use aster_shell::office::SlideNotice;
use aster_slides::clip::{CellClip, ShapeClip, SlideClip};
use aster_slides::text_clip::TextClip;
use aster_surface::slide_view::{NewShape, Selection, SlideView};
use slint::SharedString;

use super::slides_ui::after_change;
use super::{AppWindow, Shell, refresh_status};

/// What the last copy from a presentation put on the clipboard.
#[derive(Clone, Debug)]
pub(crate) enum SlideClipboard {
    Shapes {
        text: String,
        clip: ShapeClip,
    },
    Slide {
        text: String,
        clip: SlideClip,
    },
    /// A range of table cells, with the text that went on the system
    /// clipboard (tab between cells, line break between rows).
    Cells {
        text: String,
        clip: CellClip,
    },
    /// Selected text with its runs' formats, links and paragraphs; `text` is
    /// what went on the system clipboard with it.
    Text {
        text: String,
        clip: TextClip,
    },
}

impl SlideClipboard {
    fn text(&self) -> &str {
        match self {
            SlideClipboard::Shapes { text, .. }
            | SlideClipboard::Slide { text, .. }
            | SlideClipboard::Cells { text, .. }
            | SlideClipboard::Text { text, .. } => text,
        }
    }
}

/// The text of the shapes of a clip, a line for each shape that has some.
fn shapes_text(strings: &Strings, clip: &ShapeClip) -> String {
    let text: Vec<String> = clip
        .shapes
        .iter()
        .filter_map(|shape| shape.text.as_ref())
        .map(|body| body.plain_text())
        .filter(|text| !text.trim().is_empty())
        .collect();
    if text.is_empty() {
        // Pictures and shapes without text.
        let pictures = clip
            .shapes
            .iter()
            .all(|shape| shape.role == aster_slides::Role::Picture);
        if pictures {
            strings.clipboard_picture.to_owned()
        } else if !clip.groups.is_empty() {
            // Groups without text: the stand-in names what was copied.
            strings.shape_group.to_owned()
        } else {
            strings.menu_shape.to_owned()
        }
    } else {
        text.join("\n")
    }
}

fn slide_text(strings: &Strings, clip: &SlideClip) -> String {
    let text: Vec<String> = clip
        .slides
        .iter()
        .flat_map(|slide| &slide.shapes)
        .filter(|shape| !shape.inherited)
        .filter_map(|shape| shape.text.as_ref())
        .map(|body| body.plain_text())
        .filter(|text| !text.trim().is_empty())
        .collect();
    if text.is_empty() {
        strings.clipboard_slide.to_owned()
    } else {
        text.join("\n")
    }
}

/// Copy (or cut) the selected text: its plain text for the system clipboard
/// and, next to it, the clip with its formats and links. `None` when no text
/// is selected. A cut is the same copy followed by the plain cut, which takes
/// the text out in one step.
fn copy_text(view: &mut SlideView, cut: bool) -> Option<(String, Option<TextClip>)> {
    let rich = view.copy_text_rich();
    let text = view.copy(cut)?;
    // The clip stands for the text only while it is that text.
    let rich = rich.filter(|clip| clip.text == text);
    Some((text, rich))
}

/// Which of the edit commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edit {
    Copy,
    Cut,
    Paste,
    SelectAll,
}

/// The window's own Edit menu on a slide: copy, cut, paste, select all.
/// Always true (the presentation in front takes the command, whether or not
/// anything changed); false when there is no presentation in front.
pub(crate) fn edit(ui: &AppWindow, shell: &mut Shell, what: Edit) -> bool {
    let strings = shell.language.strings();
    let Some(tab) = shell.active_slides() else {
        return false;
    };
    // Everything waits for a composition to end.
    if tab.view.is_composing() {
        return true;
    }
    let mut stored = None;
    let changed = match what {
        Edit::Copy | Edit::Cut => {
            let cut = what == Edit::Cut;
            if tab.view.strip_has_focus() {
                match tab.view.copy_slide(cut) {
                    Some(clip) => {
                        let text = slide_text(strings, &clip);
                        stored = Some(SlideClipboard::Slide { text, clip });
                        cut
                    }
                    None => false,
                }
            } else if let Some((text, rich)) = copy_text(&mut tab.view, cut) {
                ui.invoke_copy_to_clipboard(text.clone().into());
                // The formats and links stay in the window, next to the plain
                // text, for a paste into a presentation (this one or another).
                if let Some(clip) = rich {
                    stored = Some(SlideClipboard::Text { text, clip });
                }
                cut
            } else if let Some(clip) = tab.view.copy_cells(cut) {
                // A range of cells: the cells themselves for a paste here,
                // their text for any other program. Cut cleared them.
                let text = clip.text.clone();
                stored = Some(SlideClipboard::Cells { text, clip });
                cut
            } else if let Some(text) = super::slides_table::cells_text(&tab.view) {
                // A range of cells that cannot be a clip: their text.
                ui.invoke_copy_to_clipboard(text.into());
                cut && tab.view.delete(false)
            } else {
                match tab.view.copy_shapes(cut) {
                    Some(clip) => {
                        let text = shapes_text(strings, &clip);
                        stored = Some(SlideClipboard::Shapes { text, clip });
                        cut
                    }
                    None => false,
                }
            }
        }
        Edit::Paste => {
            let text: SharedString = ui.invoke_clipboard_text();
            return paste(ui, shell, text.as_str());
        }
        Edit::SelectAll => tab.view.select_all(),
    };
    if let Some(clipboard) = stored {
        ui.invoke_copy_to_clipboard(clipboard.text().into());
        shell.slide_clip = Some(clipboard);
    }
    if changed {
        after_change(ui, shell);
    } else {
        super::present(ui, shell);
    }
    true
}

/// Paste `text`, what the system clipboard holds: the shapes or slide last
/// copied here if the clipboard still holds their text, else the text into
/// the shape being typed into or selected, or as a new text box where no
/// shape is.
fn paste(ui: &AppWindow, shell: &mut Shell, text: &str) -> bool {
    let ours = shell
        .slide_clip
        .as_ref()
        .filter(|clip| clip.text() == text)
        .cloned();
    // Nothing of ours and no text: a picture the clipboard holds (a
    // screenshot) goes in the middle of the slide.
    if ours.is_none()
        && let Some(done) = super::slides_picture::paste_picture(ui, shell, text)
    {
        return done;
    }
    let Some(tab) = shell.active_slides() else {
        return false;
    };
    // A text clip is used only where it can be pasted (a caret or a text
    // selection); anywhere else the same text is pasted as plain text.
    let ours = ours.filter(|clip| match clip {
        SlideClipboard::Text { clip, .. } => tab.view.can_paste_text_rich(clip),
        _ => true,
    });
    let mut left_out = 0;
    let mut refused = None;
    let changed = match ours {
        Some(SlideClipboard::Cells { clip, .. }) => {
            if tab.view.strip_has_focus() {
                false
            } else {
                match tab.view.paste_cells(&clip) {
                    Ok(done) => done,
                    Err(error) => {
                        refused = Some(error);
                        false
                    }
                }
            }
        }
        // Text with tabs and lines for the cells of a table: a field to a
        // cell (the view says what stops it).
        None if !tab.view.strip_has_focus()
            && super::slides_cells::text_is_for_cells(&tab.view, text) =>
        {
            match tab.view.paste_cells_text(text) {
                Ok(done) => done,
                Err(error) => {
                    refused = Some(error);
                    false
                }
            }
        }
        Some(SlideClipboard::Text { clip, .. }) => tab.view.paste_text_rich(&clip),
        Some(SlideClipboard::Slide { clip, .. }) => {
            // Slides go where the thumbnails have the focus; from the slide
            // itself nothing is pasted.
            if tab.view.strip_has_focus() {
                // Into another presentation the slides arrive on its own
                // layouts; what it cannot hold is counted.
                let outcome = tab.view.paste_slides(&clip);
                left_out = outcome.left_out;
                outcome.pasted > 0
            } else {
                false
            }
        }
        Some(SlideClipboard::Shapes { clip, .. }) => {
            if tab.view.strip_has_focus() {
                false
            } else {
                let outcome = tab.view.paste_shapes(&clip);
                left_out = outcome.left_out;
                outcome.pasted > 0
            }
        }
        None if text.is_empty() || tab.view.strip_has_focus() => false,
        None => {
            // No caret in a shape's text: a new text box takes the text.
            let boxed = if matches!(
                tab.view.selection(),
                Selection::None | Selection::Shapes(_) | Selection::Objects { .. }
            ) {
                tab.view.insert_shape(NewShape::TextBox)
            } else {
                false
            };
            let typed = tab.view.paste(text);
            boxed || typed
        }
    };
    tab.notice = None;
    if changed {
        after_change(ui, shell);
    } else {
        super::present(ui, shell);
    }
    if let Some(error) = refused {
        super::slides_cells::pasted(shell, error);
        refresh_status(ui, shell);
    }
    if left_out > 0
        && let Some(tab) = shell.active_slides()
    {
        tab.notice = Some(SlideNotice::PasteLeftOut(left_out));
        refresh_status(ui, shell);
    }
    true
}
