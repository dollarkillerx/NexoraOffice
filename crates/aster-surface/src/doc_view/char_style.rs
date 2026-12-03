//! Character styles in the view: the list to offer, the style of the
//! selection, applying and removing one, editing, making and updating one.
//!
//! Sizes are points. Every command that changes the document is one step of
//! undo and does nothing while an input method composes (`false`,
//! `Ok(false)`, or `Err(NoParagraph)` for a command that makes something).
//! Applying or removing a style is recorded as a formatting change while
//! tracking is on; editing, making and updating a style are not recorded,
//! as for paragraph styles. At a caret, applying acts on the word the caret
//! is in (nothing where the caret is in no word).

use aster_writer::edit::char_style::{self as model, CharPatch};
use aster_writer::edit::record;
use aster_writer::edit::style::StyleError;
use aster_writer::{Underline, UnderlineStyle};

use super::DocView;
use crate::text_surface::Rgba8;

/// What the character style dialog shows: the style as it comes to.
#[derive(Clone, Debug, PartialEq)]
pub struct CharStyleDialog {
    pub id: String,
    pub name: String,
    pub based_on: Option<String>,
    /// The styles to choose from as the one this style is based on: id and
    /// name (not this style, none based on it).
    pub based_on_choices: Vec<(String, String)>,
    /// The paragraph style linked to this one: id and name. Editing the run
    /// properties of one edits the other.
    pub linked: Option<(String, String)>,
    pub font: Option<String>,
    pub east_asian_font: Option<String>,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// `None` for automatic.
    pub color: Option<Rgba8>,
    pub highlight: Option<Rgba8>,
}

/// The fields of a character style to change: only what is `Some` is set.
/// The size is 1 to 1638 points.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CharStyleChange {
    /// `Some(None)` for the document's own typeface.
    pub font: Option<Option<String>>,
    pub east_asian_font: Option<Option<String>>,
    pub size: Option<f32>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub strike: Option<bool>,
    /// `Some(None)` for automatic.
    pub color: Option<Option<Rgba8>>,
    pub highlight: Option<Option<Rgba8>>,
    /// `Some(None)` for none; another kind, the style itself and a style
    /// based on it are refused.
    pub based_on: Option<Option<String>>,
}

fn arc(name: &str) -> std::sync::Arc<str> {
    name.into()
}

impl DocView {
    /// The character styles to offer: id and name, best first. "No
    /// character style" (Default Paragraph Font) is not in the list; it is
    /// [`DocView::apply_character_style`] with `None`.
    pub fn character_styles(&self) -> Vec<(String, String)> {
        self.document
            .styles
            .character_styles()
            .into_iter()
            .map(|s| (s.id.to_string(), s.name.clone()))
            .collect()
    }

    /// The character style of the selection (at a caret, of the text the
    /// caret is in); `None` where the text has none or different ones.
    pub fn character_style(&self) -> Option<String> {
        let (from, to) = self.look_ends()?;
        model::character_style_at(&self.document, &from, &to).map(|s| s.to_string())
    }

    /// A character style can be applied: nothing composes, and the
    /// selection is text, or the caret is in a word.
    pub fn can_apply_character_style(&self) -> bool {
        if !self.can_edit_styles() {
            return false;
        }
        let Some((from, to)) = self.look_ends() else {
            return false;
        };
        from != to || self.word_around(&from).0 != self.word_around(&from).1
    }

    /// Give the selection the character style `id`, or with `None` take its
    /// character style away. One step of undo, recorded as a formatting
    /// change while tracking. `Ok(false)` where nothing changes, nothing
    /// can be styled (see [`DocView::can_apply_character_style`]) or an
    /// input method composes; `Err` for an id that is no character style.
    pub fn apply_character_style(&mut self, id: Option<&str>) -> Result<bool, StyleError> {
        if let Some(id) = id {
            match self.document.styles.get(id) {
                None => return Err(StyleError::UnknownStyle),
                Some(s) if s.kind != aster_writer::StyleKind::Character => {
                    return Err(StyleError::NotCharacterStyle);
                }
                Some(_) => {}
            }
        }
        if !self.can_apply_character_style() {
            return Ok(false);
        }
        let Some((from, to)) = self.look_ends() else {
            return Ok(false);
        };
        let (from, to) = if from == to {
            self.word_around(&from)
        } else {
            (from, to)
        };
        let id = id.map(str::to_owned);
        let who = self.recorder();
        Ok(self.apply(None, true, |document, selection| {
            let mut changed = false;
            record::format(document, who.as_ref(), &from, &to, |d| {
                changed = matches!(
                    model::apply_character_style(d, &from, &to, id.as_deref()),
                    Ok(true)
                );
            });
            changed.then(|| selection.clone())
        }))
    }

    /// What the dialog shows for the character style `id`; `None` for an id
    /// that is no character style.
    pub fn character_style_format(&self, id: &str) -> Option<CharStyleDialog> {
        let f = model::character_style_format(&self.document, id)?;
        Some(CharStyleDialog {
            id: f.id.to_string(),
            name: f.name,
            based_on: f.based_on.map(|s| s.to_string()),
            based_on_choices: f
                .based_on_choices
                .into_iter()
                .map(|r| (r.id.to_string(), r.name))
                .collect(),
            linked: f.linked.map(|r| (r.id.to_string(), r.name)),
            font: f.font.map(|s| s.to_string()),
            east_asian_font: f.east_asian_font.map(|s| s.to_string()),
            size: f.size,
            bold: f.bold,
            italic: f.italic,
            underline: f.underline.is_some(),
            strike: f.strike,
            color: f.color,
            highlight: f.highlight,
        })
    }

    /// Set the fields of `change` on the character style `id`; the styles
    /// based on it, the text that has it and the paragraph style linked to
    /// it follow. One step of undo, not recorded. `Ok(true)` when something
    /// changed; `Ok(false)` when nothing did or an input method composes;
    /// `Err` (nothing changed) for an unknown style, one that is no
    /// character style, a size out of range, or a bad `based_on`.
    pub fn modify_character_style(
        &mut self,
        id: &str,
        change: &CharStyleChange,
    ) -> Result<bool, StyleError> {
        let patch = patch_of(change);
        let mut probe = self.document.clone();
        model::modify_character_style(&mut probe, id, &patch)?;
        if !self.can_edit_styles() {
            return Ok(false);
        }
        let id = id.to_owned();
        Ok(self.apply(None, true, |document, selection| {
            matches!(
                model::modify_character_style(document, &id, &patch),
                Ok(true)
            )
            .then(|| selection.clone())
        }))
    }

    /// Make a character style named `name` (1 to 100 characters, not the
    /// name of a style, ignoring case), based on the character style
    /// `based_on` or none, and return its id. With `from_caret` it takes
    /// what the text at the caret sets by itself (font, size, bold, italic,
    /// underline, strike, colour, highlight) and that text is given the
    /// style. One step of undo, not recorded. `Err` changes nothing;
    /// `Err(NoParagraph)` is also what an input method composing gives.
    pub fn add_character_style(
        &mut self,
        name: &str,
        based_on: Option<&str>,
        from_caret: bool,
    ) -> Result<String, StyleError> {
        if !self.can_edit_styles() {
            return Err(StyleError::NoParagraph);
        }
        let from = if from_caret { self.caret_pos() } else { None };
        if from_caret && from.is_none() {
            return Err(StyleError::NoParagraph);
        }
        let mut probe = self.document.clone();
        let id = model::add_character_style(&mut probe, name, based_on, from.as_ref())?;
        let (name, based_on) = (name.to_owned(), based_on.map(str::to_owned));
        let made = self.apply(None, true, |document, selection| {
            model::add_character_style(document, &name, based_on.as_deref(), from.as_ref())
                .ok()
                .map(|_| selection.clone())
        });
        if made {
            Ok(id.to_string())
        } else {
            Err(StyleError::NoParagraph)
        }
    }

    /// "Update the style to match the selection" for a character style: it
    /// takes what the text at the caret sets by itself. One step of undo.
    /// `Ok(false)` where there is nothing to take or an input method
    /// composes.
    pub fn update_character_style_from_selection(&mut self, id: &str) -> Result<bool, StyleError> {
        if !self.can_edit_styles() {
            return Ok(false);
        }
        let Some(at) = self.caret_pos() else {
            return Err(StyleError::NoParagraph);
        };
        let mut probe = self.document.clone();
        model::update_character_style_from(&mut probe, id, &at)?;
        let id = id.to_owned();
        Ok(self.apply(None, true, |document, selection| {
            matches!(
                model::update_character_style_from(document, &id, &at),
                Ok(true)
            )
            .then(|| selection.clone())
        }))
    }
}

fn patch_of(c: &CharStyleChange) -> CharPatch {
    CharPatch {
        font: c.font.as_ref().map(|f| f.as_deref().map(arc)),
        east_asian_font: c.east_asian_font.as_ref().map(|f| f.as_deref().map(arc)),
        size: c.size,
        bold: c.bold,
        italic: c.italic,
        underline: c.underline.map(|on| {
            on.then_some(Underline {
                style: UnderlineStyle::Single,
                color: None,
            })
        }),
        strike: c.strike,
        color: c.color,
        highlight: c.highlight,
        based_on: c.based_on.as_ref().map(|n| n.as_deref().map(arc)),
    }
}
