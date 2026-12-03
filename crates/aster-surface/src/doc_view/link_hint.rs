//! What a status bar shows for a link: the address of a web link, the name of
//! a bookmark a person made, and for one of Word's own hidden bookmarks
//! (`_Toc…` of a table of contents, `_Ref…` of a cross reference) the text of
//! the paragraph it marks and the label of its page, because the bookmark's
//! name says nothing to a reader.

use super::DocView;

/// The longest paragraph text a hint holds, in characters (the last one is
/// an ellipsis when the text was cut).
pub const MAX_HINT_TEXT: usize = 80;

/// What to show for a link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkHint {
    /// A web address, a file or any other target that is not in the
    /// document, as written.
    Address(String),
    /// A bookmark of the document whose name is for people.
    Bookmark(String),
    /// A hidden bookmark: the text of the paragraph it is in (as long as
    /// [`MAX_HINT_TEXT`] allows) and the label of the page it is on, `None`
    /// where it is not on a page of its own (a note, a text box) or not laid
    /// out.
    Place { text: String, page: Option<String> },
    /// A link inside the document to a bookmark that is not there.
    Missing(String),
}

/// `text` as one line of at most [`MAX_HINT_TEXT`] characters.
fn clipped(text: &str) -> String {
    let line: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= MAX_HINT_TEXT {
        return line;
    }
    let mut out: String = line.chars().take(MAX_HINT_TEXT - 1).collect();
    out.push('\u{2026}');
    out
}

impl DocView {
    /// What to show for the link `target`: see [`LinkHint`].
    pub fn link_hint(&self, target: &str) -> LinkHint {
        let Some(name) = target.strip_prefix('#').filter(|n| !n.is_empty()) else {
            return LinkHint::Address(target.to_owned());
        };
        let Some(bookmark) = self.document.bookmark(name) else {
            return LinkHint::Missing(name.to_owned());
        };
        if !bookmark.hidden {
            return LinkHint::Bookmark(bookmark.name);
        }
        let text = self
            .document
            .paragraph(&bookmark.start.path)
            .map(|p| clipped(&p.text()))
            .unwrap_or_default();
        let page = self
            .layout
            .page_of(&bookmark.start)
            .and_then(|index| self.layout.pages.get(index))
            .map(|page| page.label.clone());
        LinkHint::Place { text, page }
    }

    /// The hint for the link under a point of the window (physical pixels);
    /// `None` where there is no link.
    pub fn link_hint_at(&self, x: f64, y: f64) -> Option<LinkHint> {
        let target = self.link_at(x, y)?;
        Some(self.link_hint(&target))
    }

    /// The hint for the link the caret is in (or all the selection has).
    pub fn link_hint_at_caret(&self) -> Option<LinkHint> {
        let target = self.link_at_caret()?;
        Some(self.link_hint(&target))
    }
}
