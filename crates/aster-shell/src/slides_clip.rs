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
//! Pasting plain text with no caret in text makes a text box with it: the
//! text box is one step of the history and the text another.
//!
//! With a range of table cells selected, Copy puts their text on the
//! clipboard (tabs between cells, line breaks between rows) and Cut also
//! clears it; neither takes the table. Pasting text puts it into the first
//! cell of the range, replacing that cell's text.

use aster_shell::i18n::Strings;
use aster_shell::office::SlideNotice;
use aster_slides::clip::{ShapeClip, SlideClip};
use aster_surface::slide_view::{NewShape, Selection};
use slint::SharedString;

use super::slides_ui::after_change;
use super::{AppWindow, Shell, refresh_status};

/// What the last copy from a presentation put on the clipboard.
#[derive(Clone, Debug)]
pub(crate) enum SlideClipboard {
    Shapes { text: String, clip: ShapeClip },
    Slide { text: String, clip: SlideClip },
}

impl SlideClipboard {
    fn text(&self) -> &str {
        match self {
            SlideClipboard::Shapes { text, .. } | SlideClipboard::Slide { text, .. } => text,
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
            } else if let Some(text) = tab.view.copy(cut) {
                ui.invoke_copy_to_clipboard(text.into());
                cut
            } else if let Some(text) = super::slides_table::cells_text(&tab.view) {
                // A range of cells: their text (see `slides_table`).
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
    let Some(tab) = shell.active_slides() else {
        return false;
    };
    let mut left_out = 0;
    let changed = match ours {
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
            let boxed = if matches!(tab.view.selection(), Selection::None | Selection::Shapes(_)) {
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
    if left_out > 0
        && let Some(tab) = shell.active_slides()
    {
        tab.notice = Some(SlideNotice::PasteLeftOut(left_out));
        refresh_status(ui, shell);
    }
    true
}
