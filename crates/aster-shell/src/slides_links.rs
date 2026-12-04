//! Links on the text and the shapes of a presentation, in the window: the
//! Link dialog (Format menu, Cmd+K), Open Link and Remove Link of the Slide
//! menu, the status bar's hint while the pointer rests on a link, and
//! Cmd+click (Ctrl elsewhere) that follows it.
//!
//! The work is the view's (`aster_surface::slide_view`, `editing/links.rs`);
//! this module asks it what is under the pointer and what the selection
//! holds, and hands an address to the opener. Only `http`, `https` and
//! `mailto` addresses are ever opened (the view checks it, and so does the
//! platform's opener); a link to a file or to anything else is only shown.
//!
//! # The dialog
//!
//! It opens with what [`SlideView::link_state`] says: on a caret inside a
//! link the whole link is edited, on a word the word, on a selected range the
//! range, on selected shapes the shapes. It offers an address (checked with
//! `LinkKind::address`, each `LinkError` explained in the dialog), a slide of
//! this presentation from a list (number and title), or one of next,
//! previous, first, last slide and end show, with a tooltip. "Remove Link"
//! is there when there is a link to take off. One OK is one step of undo; a
//! dialog that opens while an input method composes lets the view commit
//! (`set_link` does).
//!
//! The Slide menu's codes: 311 opens the dialog, 312 follows the link at the
//! caret or of the selected shape, 313 removes it.
//!
//! # Following
//!
//! A plain click edits as before. Cmd+click asks the view to follow the link
//! under the pointer ([`SlideView::follow_link_at`]): a slide link goes to
//! the slide, an address is opened, and a link the program does not follow
//! says so in the status bar. While an input method composes neither the hint
//! nor the click happens.

use aster_shell::i18n::{self, Strings};
use aster_slides::{LinkError, LinkKind, Presentation};
use aster_surface::slide_view::{LinkFollow, LinkHint, LinkState, LinkTarget, SlideView};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use super::slides_deck::close;
use super::slides_ui::after_change;
use super::{AppWindow, DeckForm, Shell, refresh_status};
use aster_shell::office::SlideNotice;

/// The words of the jumps, in the order of the dialog's chips.
const JUMPS: [LinkKind; 5] = [
    LinkKind::Next,
    LinkKind::Previous,
    LinkKind::First,
    LinkKind::Last,
    LinkKind::EndShow,
];

/// Tell the Slide menu what the link items may do.
pub(crate) fn sync(form: &DeckForm<'_>, view: &SlideView, idle: bool) {
    let state = view.link_state();
    form.set_can_link(idle && !matches!(state, LinkState::Unavailable));
    form.set_can_open_link(idle && matches!(state, LinkState::One { .. }));
    form.set_can_remove_link(idle && view.can_remove_link());
}

/// The menu's codes of the links (see the module documentation).
pub(crate) fn menu(ui: &AppWindow, shell: &mut Shell, code: i32) {
    match code {
        311 => open_dialog(ui, shell),
        312 => open_selected(ui, shell),
        313 => {
            let Some(tab) = shell.active_slides() else {
                return;
            };
            if !tab.view.is_composing() && tab.view.set_link(None, None) {
                after_change(ui, shell);
            }
        }
        _ => {}
    }
}

/// How a slide is called in the list and in the hints: its number and, when it
/// has one, its title.
fn slide_text(strings: &Strings, presentation: &Presentation, index: usize) -> String {
    let number = (index + 1).to_string();
    match presentation.slides.get(index).and_then(|s| s.title()) {
        Some(title) => i18n::fill(
            &i18n::fill(strings.dk_link_target_slide, "number", &number),
            "title",
            &title,
        ),
        None => i18n::fill(strings.dk_link_target_slide_plain, "number", &number),
    }
}

// --- The dialog ---

/// Open the Link dialog for the selection (Format → Link…, Cmd+K).
pub(crate) fn open_dialog(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(tab) = shell.active_slides() else {
        return;
    };
    let view = &tab.view;
    if view.is_composing() || view.is_presenting() {
        return;
    }
    let state = view.link_state();
    if matches!(state, LinkState::Unavailable) {
        return;
    }
    let presentation = view.presentation();
    let ids: Vec<u64> = presentation.slides.iter().map(|s| s.id).collect();
    let rows: Vec<SharedString> = (0..ids.len())
        .map(|i| slide_text(strings, presentation, i).into())
        .collect();
    let (mut kind, mut address, mut jump, mut slide, mut tooltip) =
        (0, String::new(), 0, view.current() as i32, String::new());
    let mut removable = false;
    match &state {
        LinkState::One { link, .. } => {
            removable = true;
            tooltip = link.tooltip.clone().unwrap_or_default();
            match &link.kind {
                LinkKind::Address(text) | LinkKind::Other(text) => address = text.clone(),
                LinkKind::Slide(target) => {
                    kind = 1;
                    slide = presentation
                        .slide_index(*target)
                        .map_or(-1, |index| index as i32);
                }
                other => {
                    kind = 2;
                    jump = JUMPS.iter().position(|j| j == other).unwrap_or(0) as i32;
                }
            }
        }
        LinkState::Mixed => removable = true,
        _ => {}
    }
    let form = ui.global::<DeckForm>();
    form.set_lk_kind(kind);
    form.set_lk_address(address.into());
    form.set_lk_jump(jump);
    form.set_lk_slides(ModelRc::new(VecModel::from(rows)));
    form.set_lk_slide(slide);
    form.set_lk_tooltip(tooltip.into());
    form.set_lk_can_remove(removable);
    form.set_lk_problem(SharedString::new());
    form.set_open(4);
    shell.deck.for_tab = Some(id);
    shell.deck.link_ids = ids;
}

fn problem(strings: &Strings, error: LinkError) -> &'static str {
    match error {
        LinkError::Empty => strings.dk_link_err_empty,
        LinkError::TooLong => strings.dk_link_err_long,
        LinkError::BadCharacter => strings.dk_link_err_char,
        LinkError::Scheme => strings.dk_link_err_scheme,
    }
}

/// OK in the dialog (`remove`: the Remove Link button). A wrong address or
/// no slide chosen keeps the dialog open and says so.
pub(crate) fn accept(ui: &AppWindow, shell: &mut Shell, remove: bool) {
    let strings = shell.language.strings();
    let form = ui.global::<DeckForm>();
    let (link, tooltip) = if remove {
        (None, None)
    } else {
        let kind = match form.get_lk_kind() {
            0 => match LinkKind::address(form.get_lk_address().as_str()) {
                Ok(kind) => kind,
                Err(error) => {
                    form.set_lk_problem(problem(strings, error).into());
                    return;
                }
            },
            1 => {
                let id = usize::try_from(form.get_lk_slide())
                    .ok()
                    .and_then(|i| shell.deck.link_ids.get(i).copied());
                match id {
                    Some(id) => LinkKind::Slide(id),
                    None => {
                        form.set_lk_problem(strings.dk_link_err_slide.into());
                        return;
                    }
                }
            }
            _ => usize::try_from(form.get_lk_jump())
                .ok()
                .and_then(|i| JUMPS.get(i))
                .cloned()
                .unwrap_or(LinkKind::Next),
        };
        let tooltip = form.get_lk_tooltip().to_string();
        let tooltip = (!tooltip.trim().is_empty()).then_some(tooltip);
        (Some(kind), tooltip)
    };
    let id = shell.deck.for_tab;
    close(ui, shell);
    if shell.tabs.active_id() != id {
        return;
    }
    if let Some(tab) = shell.active_slides()
        && tab.view.set_link(link, tooltip)
    {
        after_change(ui, shell);
    }
}

// --- Hover and following ---

/// The words of a link under the pointer, for the status bar: how to follow
/// it, and where it goes.
pub(crate) fn hint_text(strings: &Strings, presentation: &Presentation, hint: &LinkHint) -> String {
    let key = if cfg!(target_os = "macos") {
        "Cmd"
    } else {
        "Ctrl"
    };
    let place = |text: &str| {
        i18n::fill(
            &i18n::fill(strings.link_follow_place, "key", key),
            "text",
            text,
        )
    };
    let text = match &hint.target {
        LinkTarget::Address(address) => i18n::fill(
            &i18n::fill(strings.link_follow, "key", key),
            "address",
            address,
        ),
        LinkTarget::Slide(index) => place(&slide_text(strings, presentation, *index)),
        LinkTarget::MissingSlide => strings.dk_link_missing_slide.to_owned(),
        LinkTarget::Next => place(strings.dk_link_next),
        LinkTarget::Previous => place(strings.dk_link_previous),
        LinkTarget::First => place(strings.dk_link_first),
        LinkTarget::Last => place(strings.dk_link_last),
        LinkTarget::EndShow => place(strings.dk_link_end),
        LinkTarget::Other(_) => strings.dk_link_follow_other.to_owned(),
    };
    match &hint.tooltip {
        Some(tip) => format!("{tip} · {text}"),
        None => text,
    }
}

/// The pointer moved over the slide (physical pixels): the status bar says
/// where a link under it goes.
pub(crate) fn hover(ui: &AppWindow, shell: &mut Shell, x: f64, y: f64) {
    let Some(tab) = shell.active_slides() else {
        return;
    };
    let hint = if tab.view.is_composing() || tab.view.is_presenting() {
        None
    } else {
        tab.view.link_hint_at(x, y)
    };
    if hint != tab.link_hover {
        tab.link_hover = hint;
        refresh_status(ui, shell);
    }
}

/// Cmd+click (Ctrl elsewhere) at a point of the slide (physical pixels):
/// follows a link there. Returns whether there was one, so the click is
/// taken.
pub(crate) fn follow_click(ui: &AppWindow, shell: &mut Shell, x: f64, y: f64) -> bool {
    let Some(tab) = shell.active_slides() else {
        return false;
    };
    if tab.view.is_composing() || tab.view.is_presenting() {
        return false;
    }
    let Some(follow) = tab.view.follow_link_at(x, y) else {
        return false;
    };
    followed(ui, shell, follow);
    true
}

/// Open the link at the caret or of the selected shape (the Slide menu).
fn open_selected(ui: &AppWindow, shell: &mut Shell) {
    let Some(tab) = shell.active_slides() else {
        return;
    };
    if tab.view.is_composing() || tab.view.is_presenting() {
        return;
    }
    let LinkState::One { link, .. } = tab.view.link_state() else {
        return;
    };
    let target = match &link.kind {
        kind @ LinkKind::Address(text) | kind @ LinkKind::Other(text) => match kind.openable() {
            Some(url) => LinkTarget::Address(url.to_owned()),
            None => LinkTarget::Other(text.clone()),
        },
        LinkKind::Slide(id) => match tab.view.presentation().slide_index(*id) {
            Some(index) => LinkTarget::Slide(index),
            None => LinkTarget::MissingSlide,
        },
        LinkKind::Next => LinkTarget::Next,
        LinkKind::Previous => LinkTarget::Previous,
        LinkKind::First => LinkTarget::First,
        LinkKind::Last => LinkTarget::Last,
        LinkKind::EndShow => LinkTarget::EndShow,
    };
    let follow = tab.view.follow_link(&target);
    followed(ui, shell, follow);
}

/// What came of following a link: an address is opened, a jump is drawn, the
/// rest is said in the status bar.
fn followed(ui: &AppWindow, shell: &mut Shell, follow: LinkFollow) {
    let notice = match follow {
        LinkFollow::Done => {
            after_change(ui, shell);
            return;
        }
        LinkFollow::Open(url) => match open_address(&url) {
            Ok(()) => None,
            Err(aster_platform::links::OpenError::Refused) => Some(SlideNotice::LinkRefused),
            Err(error) => {
                eprintln!("aster-shell: {error}");
                None
            }
        },
        LinkFollow::NotFollowed(_) => Some(SlideNotice::LinkNotFollowed),
        LinkFollow::Missing => Some(SlideNotice::LinkGone),
        LinkFollow::Ended => None,
    };
    if let Some(tab) = shell.active_slides() {
        tab.notice = notice;
    }
    refresh_status(ui, shell);
}

/// Hand an address to the system's browser or mail program: web and e-mail
/// addresses only. In tests the address is recorded and nothing is opened.
#[cfg(not(test))]
pub(crate) fn open_address(url: &str) -> Result<(), aster_platform::links::OpenError> {
    aster_platform::links::open(url)
}

#[cfg(test)]
thread_local! {
    /// The addresses the window handed to the opener, in order.
    pub(crate) static OPENED: std::cell::RefCell<Vec<String>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
pub(crate) fn open_address(url: &str) -> Result<(), aster_platform::links::OpenError> {
    if !aster_platform::links::is_openable(url) {
        return Err(aster_platform::links::OpenError::Refused);
    }
    OPENED.with(|opened| opened.borrow_mut().push(url.to_owned()));
    Ok(())
}
