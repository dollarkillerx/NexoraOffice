//! AI at the caret, in the window: the small prompt under the caret (Cmd+I
//! in the brief; Cmd+Shift+I here, because Cmd+I is italic) in a Markdown
//! tab, a Word tab and a sheet, and the "Ask AI…" item of the right-click
//! menu. What a request carries and what the answer is cleaned into is in
//! `inline_ai.rs` (no window there); this file owns the state of the open
//! prompt, the streaming thread and the way an accepted answer gets into
//! the tab.
//!
//! The prompt is something the person starts, on the text they point at, so
//! it does not need the document's access level of the assistant. It does
//! send text to the provider, so the first use shows a notice naming the
//! provider ("do not ask again" is remembered per provider in
//! `inline-ai.json`), and without a provider that can be called the prompt
//! says so and offers the assistant's settings.
//!
//! The answer streams into a dimmed preview in the card; nothing is in the
//! document until it is accepted. Accepting goes through the tab's tools
//! (`replace_selection`, `write_cells`) by [`agent::run_on_document`], with
//! the fingerprint taken when the prompt opened: an edit of the tab like any
//! other (one undo step, refused while an input method composes), and
//! refused if the document changed meanwhile.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use aster_ai::{AiError, ProviderConfig, connect};
use aster_sheets::CellRef;
use aster_shell::i18n::{self, Language};
use aster_shell::i18n_inline::{self, InlineStrings};
use aster_shell::inline_ai::{self, Medium, Notices, Purpose, SheetContext, Surround};
use aster_shell::tabs::{DocKind, TabId};
use serde_json::json;
use slint::{ComponentHandle, ModelRc, VecModel};

use crate::{AppWindow, Content, ContextEntry, ContextForm, InlineAi, Shell, agent, deliver};

/// The Ask AI row of the context menu (`context-run` in `app.slint`).
pub(crate) const ASK_ROW: i32 = 900;

/// The row under it that opens the small prompt at the caret.
pub(crate) const ASK_AT_CARET_ROW: i32 = 901;

/// The most of a selection that goes to the assistant as a chip, in
/// characters (the context block shows fewer; the model reads the rest
/// with `get_selection`).
const MAX_QUOTE_CHARS: usize = 20_000;

/// What the prompt shows (the numbers of `InlineAi.state`).
const CLOSED: i32 = 0;
const NOTICE: i32 = 1;
const NO_PROVIDER: i32 = 2;
const PROMPT: i32 = 3;
const WRITING: i32 = 4;

/// The state of the prompt in the shell.
#[derive(Default)]
pub(crate) struct Inline {
    session: Option<Session>,
    notices: Option<Notices>,
    /// Where the notices are kept; `None` until first needed (tests set it).
    pub(crate) notices_file: Option<Option<PathBuf>>,
    generation: u64,
    inbox: Arc<Mutex<Inbox>>,
}

/// What the streaming thread leaves for the interface thread.
#[derive(Default)]
struct Inbox {
    generation: u64,
    text: String,
    result: Option<Result<inline_ai::Answer, AiError>>,
    /// A drain is on its way to the interface thread.
    posted: bool,
}

/// One open prompt.
struct Session {
    tab: TabId,
    purpose: Purpose,
    medium: Medium,
    title: String,
    surround: Surround,
    /// The cell and what is around it, for a formula.
    sheet: Option<(SheetContext, usize, CellRef)>,
    /// What the tab was when the prompt opened; accepting needs it unchanged.
    fingerprint: Option<String>,
    provider: Option<ProviderConfig>,
    key: Option<String>,
    redact: bool,
    /// The words the answer on screen was asked with.
    asked: Option<String>,
    answer: String,
    /// The answer is complete.
    done: bool,
    cancel: Option<Arc<AtomicBool>>,
}

fn strings(shell: &Shell) -> &'static InlineStrings {
    i18n_inline::text(shell.language)
}

/// Put the texts of a language into the window (with the others when the
/// language is chosen).
pub(crate) fn install_text(ui: &AppWindow, language: Language) {
    let t = i18n_inline::text(language);
    let form = ui.global::<InlineAi>();
    form.set_menu_title(t.menu_ask_caret.into());
    form.set_t_hint_ask(t.hint_ask.into());
    form.set_t_hint_stop(t.hint_stop.into());
    form.set_t_hint_accept(t.hint_accept.into());
    form.set_t_writing(t.writing.into());
    form.set_t_continue(t.notice_continue.into());
    form.set_t_never(t.notice_never.into());
    form.set_t_cancel(t.notice_cancel.into());
    form.set_t_open_settings(t.open_settings.into());
    form.set_t_accept(t.accept.into());
    form.set_t_discard(t.discard.into());
}

/// Connect the callbacks of [`InlineAi`] to this module.
pub(crate) fn connect_callbacks(ui: &AppWindow, shell: &Rc<RefCell<Shell>>) {
    let form = ui.global::<InlineAi>();
    macro_rules! on {
        ($register:ident, |$ui:ident, $shell:ident $(, $arg:ident)*| $body:block) => {{
            let shell = shell.clone();
            let weak = ui.as_weak();
            form.$register(move |$($arg),*| {
                let (Some($ui), Ok(mut $shell)) = (weak.upgrade(), shell.try_borrow_mut()) else {
                    return;
                };
                let $shell = &mut *$shell;
                $body
            });
        }};
    }
    on!(on_ask, |ui, shell| {
        open(&ui, shell);
    });
    on!(on_enter, |ui, shell, wish| {
        enter(&ui, shell, wish.as_str());
    });
    on!(on_accept, |ui, shell| {
        accept(&ui, shell);
    });
    on!(on_escape, |ui, shell| {
        escape(&ui, shell);
    });
    on!(on_edited, |ui, shell, _wish| {
        let _ = shell;
        ui.global::<InlineAi>().set_note("".into());
    });
    on!(on_open_settings, |ui, shell| {
        close(&ui, shell);
        open_settings(&ui);
    });
    on!(on_notice_answer, |ui, shell, choice| {
        notice_answer(&ui, shell, choice);
    });
    on!(on_ask_in_panel, |ui, shell| {
        ask_in_panel(&ui, shell);
    });
}

// --- Opening and closing ------------------------------------------------------

/// Open the prompt under the caret (or the cell) of the tab in front.
pub(crate) fn open(ui: &AppWindow, shell: &mut Shell) {
    if shell.inline_ai.session.is_some() {
        // Already open: the keyboard goes back to it.
        return;
    }
    if ui.get_dialog_kind() != 0 || shell.pending.is_some() {
        return;
    }
    let Some((id, kind, title)) = shell
        .tabs
        .active()
        .map(|tab| (tab.id, tab.kind, tab.title.clone()))
    else {
        return;
    };
    let scale = f64::from(ui.window().scale_factor()).max(0.5);
    let setup = agent::inline_setup(shell);
    // What the request will carry, and where the caret is (physical pixels:
    // x, top and bottom).
    let (purpose, medium, surround, sheet, place) = match (kind, shell.contents.get_mut(&id)) {
        (DocKind::Markdown, Some(Content::Markdown(editor))) => {
            if !editor.view_mode.shows_source() || editor.locked() || editor.surface.is_composing()
            {
                return;
            }
            let range = editor.document.selection().range();
            let surround = inline_ai::markdown_surround(editor.document.text(), range);
            let (x, y, _, height) = editor.surface.ime_cursor_area();
            (
                Purpose::Text,
                Medium::Markdown,
                surround,
                None,
                (x, y, y + height),
            )
        }
        (DocKind::Writer, Some(Content::Doc(tab))) => {
            if tab.view.is_composing() {
                return;
            }
            let (x, y, _, height) = tab.view.caret_rect().unwrap_or((24.0, 24.0, 0.0, 20.0));
            (
                Purpose::Text,
                Medium::Word,
                word_surround(tab),
                None,
                (x, y, y + height),
            )
        }
        (DocKind::Sheets, Some(Content::Sheet(tab))) => {
            if tab.view.is_editing() {
                return;
            }
            let at = tab.view.selected();
            let index = tab.view.sheet_index();
            let context = inline_ai::sheet_context(tab.view.workbook(), index, at);
            let place = tab
                .view
                .cell_box(at)
                .map_or((24.0, 24.0, 44.0), |(left, top, _, bottom)| {
                    (left, top, bottom)
                });
            (
                Purpose::Formula,
                Medium::Sheet,
                Surround::default(),
                Some((context, index, at)),
                place,
            )
        }
        _ => return,
    };
    let tool_args = fingerprint_call(purpose, sheet.as_ref());
    let fingerprint = agent::fingerprint_of(shell, id, tool_args.0, &tool_args.1);
    // The prompt owns the keyboard: a composition in the document is
    // dropped, as for a dialog.
    shell.leave_active_document();
    crate::stop_platform_composition(ui);
    let t = strings(shell);
    let (provider, key, redact, provider_name) = match setup {
        Some(setup) => (setup.provider, setup.key, setup.redact, setup.name),
        None => (None, None, true, String::new()),
    };
    let configured = provider
        .as_ref()
        .is_some_and(|p| !p.model.trim().is_empty() && (key.is_some() || !p.preset.needs_key()));
    let notice_off = provider
        .as_ref()
        .is_some_and(|p| notices(&mut shell.inline_ai).is_off(&p.id));
    let state = if !configured {
        NO_PROVIDER
    } else if !notice_off {
        NOTICE
    } else {
        PROMPT
    };
    // A server on this computer says so, like the panel's notice does.
    let provider_name = if provider
        .as_ref()
        .is_some_and(|p| aster_ai::is_loopback_url(&p.base_url))
    {
        i18n::fill(t.local_provider, "provider", &provider_name)
    } else {
        provider_name
    };
    let notice_text = match (purpose, surround.selection.is_some()) {
        (Purpose::Formula, _) => t.notice_cells,
        (_, true) => t.notice_selection,
        (_, false) => t.notice_nearby,
    };
    shell.inline_ai.session = Some(Session {
        tab: id,
        purpose,
        medium,
        title,
        surround,
        sheet,
        fingerprint,
        provider,
        key,
        redact,
        asked: None,
        answer: String::new(),
        done: false,
        cancel: None,
    });
    let form = ui.global::<InlineAi>();
    form.set_x((place.0 / scale) as f32);
    form.set_below((place.2 / scale) as f32);
    form.set_above((place.1 / scale) as f32);
    form.set_wish("".into());
    form.set_placeholder(
        match purpose {
            Purpose::Text => t.ph_text,
            Purpose::Formula => t.ph_formula,
        }
        .into(),
    );
    form.set_notice(i18n::fill(notice_text, "provider", &provider_name).into());
    form.set_answer("".into());
    form.set_result("".into());
    form.set_note(
        if state == NO_PROVIDER {
            t.no_provider
        } else {
            ""
        }
        .into(),
    );
    form.set_can_accept(false);
    form.set_state(state);
}

/// What the fingerprint of the open tab is taken with: the tool the
/// accepting will call, and arguments of the same shape.
fn fingerprint_call(
    purpose: Purpose,
    sheet: Option<&(SheetContext, usize, CellRef)>,
) -> (&'static str, serde_json::Value) {
    match (purpose, sheet) {
        (Purpose::Formula, Some((context, ..))) => (
            "write_cells",
            json!({"sheet": context.sheet, "start": context.cell, "rows": [[""]]}),
        ),
        _ => ("replace_selection", json!({})),
    }
}

/// Whether the first-use notice is off for a provider (the answer "do not
/// ask again", shared by the prompt under the caret and the panel).
pub(crate) fn notice_is_off(shell: &mut Shell, provider: &str) -> bool {
    notices(&mut shell.inline_ai).is_off(provider)
}

/// Stop asking the first-use question for a provider.
pub(crate) fn turn_notice_off(shell: &mut Shell, provider: &str) {
    let file = shell.inline_ai.notices_file.clone().flatten();
    notices(&mut shell.inline_ai).turn_off(provider, file.as_deref());
}

fn notices(inline: &mut Inline) -> &mut Notices {
    let file = inline
        .notices_file
        .get_or_insert_with(|| {
            aster_platform::paths::data_dir().map(|dir| dir.join("inline-ai.json"))
        })
        .clone();
    inline
        .notices
        .get_or_insert_with(|| file.as_deref().map(Notices::load).unwrap_or_default())
}

/// Close the prompt; what was written stays unwritten. The keyboard goes
/// back to the document.
pub(crate) fn close(ui: &AppWindow, shell: &mut Shell) {
    let Some(session) = shell.inline_ai.session.take() else {
        return;
    };
    if let Some(cancel) = &session.cancel {
        cancel.store(true, Ordering::Relaxed);
    }
    shell.inline_ai.generation += 1;
    let form = ui.global::<InlineAi>();
    form.set_state(CLOSED);
    form.set_answer("".into());
    form.set_result("".into());
    form.set_note("".into());
    form.set_can_accept(false);
    if shell.active_surface().is_some() {
        ui.invoke_focus_document();
    }
}

/// Esc: stop a running request, else close.
fn escape(ui: &AppWindow, shell: &mut Shell) {
    let Some(session) = &mut shell.inline_ai.session else {
        return;
    };
    if let Some(cancel) = &session.cancel
        && ui.global::<InlineAi>().get_state() == WRITING
    {
        // Stopped: what was written so far is dropped, the words stay.
        cancel.store(true, Ordering::Relaxed);
        session.cancel = None;
        session.answer.clear();
        session.asked = None;
        session.done = false;
        shell.inline_ai.generation += 1;
        let form = ui.global::<InlineAi>();
        form.set_answer("".into());
        form.set_result("".into());
        form.set_can_accept(false);
        form.set_state(PROMPT);
        return;
    }
    close(ui, shell);
}

fn notice_answer(ui: &AppWindow, shell: &mut Shell, choice: i32) {
    let Some(session) = &shell.inline_ai.session else {
        return;
    };
    match choice {
        0 | 1 => {
            if choice == 1
                && let Some(provider) = session.provider.as_ref().map(|p| p.id.clone())
            {
                let file = shell.inline_ai.notices_file.clone().flatten();
                notices(&mut shell.inline_ai).turn_off(&provider, file.as_deref());
            }
            ui.global::<InlineAi>().set_state(PROMPT);
        }
        _ => close(ui, shell),
    }
}

fn open_settings(ui: &AppWindow) {
    ui.set_assistant_open(true);
    ui.set_ai_settings_count(ui.get_ai_settings_count() + 1);
}

// --- Asking ----------------------------------------------------------------------

/// Return in the prompt: accept the answer on screen when the words are
/// the ones it was asked with, else ask.
fn enter(ui: &AppWindow, shell: &mut Shell, wish: &str) {
    let Some(session) = &shell.inline_ai.session else {
        return;
    };
    if session.done && session.asked.as_deref() == Some(wish) {
        accept(ui, shell);
        return;
    }
    if wish.trim().is_empty() {
        return;
    }
    ask(ui, shell, wish);
}

/// Send the request and show the answer as it comes.
fn ask(ui: &AppWindow, shell: &mut Shell, wish: &str) {
    let t = strings(shell);
    let form = ui.global::<InlineAi>();
    let Some(session) = &mut shell.inline_ai.session else {
        return;
    };
    if let Some(limit) = session.surround.too_long() {
        form.set_note(i18n::fill(t.too_long, "limit", &limit.to_string()).into());
        return;
    }
    let Some(provider) = session.provider.clone() else {
        return;
    };
    let prompt = match (&session.purpose, &session.sheet) {
        (Purpose::Formula, Some((context, ..))) => {
            inline_ai::formula_prompt(&session.title, context, wish, session.redact)
        }
        _ => inline_ai::text_prompt(
            &session.title,
            session.medium,
            &session.surround,
            wish,
            session.redact,
        ),
    };
    let key = session.key.clone();
    let cancel = Arc::new(AtomicBool::new(false));
    session.cancel = Some(cancel.clone());
    session.asked = Some(wish.to_owned());
    session.answer.clear();
    session.done = false;
    shell.inline_ai.generation += 1;
    let generation = shell.inline_ai.generation;
    let inbox = shell.inline_ai.inbox.clone();
    if let Ok(mut inbox) = inbox.lock() {
        *inbox = Inbox {
            generation,
            ..Inbox::default()
        };
    }
    form.set_answer("".into());
    form.set_result("".into());
    form.set_can_accept(false);
    form.set_note(
        if prompt.masked > 0 {
            i18n::fill(t.masked, "count", &prompt.masked.to_string())
        } else {
            String::new()
        }
        .into(),
    );
    form.set_state(WRITING);
    let weak = ui.as_weak();
    let started = std::thread::Builder::new()
        .name("aster-inline-ai".into())
        .spawn(move || {
            let model = connect(provider, key);
            let post = |inbox: &mut Inbox| {
                if !inbox.posted {
                    inbox.posted = true;
                    let _ = weak.upgrade_in_event_loop(|ui| deliver(ui, Box::new(drain)));
                }
            };
            let shared = inbox.clone();
            let result = inline_ai::ask(
                &*model,
                &prompt,
                &mut |text| {
                    if let Ok(mut inbox) = shared.lock()
                        && inbox.generation == generation
                    {
                        inbox.text.push_str(text);
                        post(&mut inbox);
                    }
                },
                &cancel,
            );
            if let Ok(mut inbox) = inbox.lock()
                && inbox.generation == generation
            {
                inbox.result = Some(result);
                post(&mut inbox);
            }
        });
    if let Err(error) = started {
        if let Some(session) = &mut shell.inline_ai.session {
            session.cancel = None;
            session.asked = None;
        }
        form.set_note(i18n::fill(t.failed, "message", &error.to_string()).into());
        form.set_state(PROMPT);
    }
}

/// What the streaming thread left: more of the answer, or its end. Runs on
/// the interface thread, once per batch.
pub(crate) fn drain(ui: &AppWindow, shell: &mut Shell) {
    let (text, result, generation) = {
        let Ok(mut inbox) = shell.inline_ai.inbox.lock() else {
            return;
        };
        inbox.posted = false;
        (
            std::mem::take(&mut inbox.text),
            inbox.result.take(),
            inbox.generation,
        )
    };
    if generation != shell.inline_ai.generation {
        return;
    }
    let t = strings(shell);
    let strings = shell.language.strings();
    let Some(session) = &mut shell.inline_ai.session else {
        return;
    };
    let form = ui.global::<InlineAi>();
    if !text.is_empty() {
        session.answer.push_str(&text);
        form.set_answer(inline_ai::clean_answer(&session.answer).into());
    }
    let Some(result) = result else {
        return;
    };
    session.cancel = None;
    form.set_state(PROMPT);
    match result {
        Err(AiError::Cancelled) => {
            session.answer.clear();
            session.asked = None;
            form.set_answer("".into());
        }
        Err(error) => {
            session.answer.clear();
            session.asked = None;
            form.set_answer("".into());
            let provider = session.provider.clone();
            form.set_note(explain(&error, provider.as_ref(), strings, t).into());
        }
        Ok(answer) => {
            session.done = true;
            let clean = inline_ai::clean_answer(&answer.text);
            let mut note = String::new();
            let mut can_accept = !clean.is_empty();
            if answer.refused {
                note = t.refused.to_owned();
                can_accept = false;
            } else if clean.is_empty() {
                note = t.empty_answer.to_owned();
            } else if answer.truncated {
                note = t.truncated.to_owned();
            }
            let mut result_line = String::new();
            if session.purpose == Purpose::Formula && can_accept {
                match inline_ai::formula_of(&clean) {
                    Ok(formula) => {
                        let shown = session.sheet.as_ref().and_then(|(_, index, at)| {
                            match shell.contents.get(&session.tab) {
                                Some(Content::Sheet(tab)) => inline_ai::formula_result(
                                    tab.view.workbook(),
                                    *index,
                                    *at,
                                    &formula,
                                ),
                                _ => None,
                            }
                        });
                        if let Some(value) = shown {
                            result_line = i18n::fill(t.formula_result, "value", &value);
                        }
                    }
                    Err(problem) => {
                        can_accept = false;
                        note = match problem {
                            inline_ai::FormulaProblem::NotFormula => t.not_formula,
                            inline_ai::FormulaProblem::Outside => t.outside,
                        }
                        .to_owned();
                    }
                }
            }
            form.set_answer(clean.into());
            form.set_result(result_line.into());
            form.set_can_accept(can_accept);
            if !note.is_empty() {
                form.set_note(note.into());
            }
        }
    }
}

/// A failed request in plain words: a server on this computer that is not
/// running is said so; anything else carries the provider's own message.
fn explain(
    error: &AiError,
    provider: Option<&ProviderConfig>,
    strings: &i18n::Strings,
    t: &InlineStrings,
) -> String {
    if let (AiError::Network(_), Some(provider)) = (error, provider)
        && aster_ai::is_loopback_url(&provider.base_url)
    {
        let address =
            aster_ai::url_origin(&provider.base_url).unwrap_or_else(|| provider.base_url.clone());
        return i18n::fill(strings.ai_models_down, "address", &address);
    }
    i18n::fill(t.failed, "message", &error.to_string())
}

// --- Accepting -----------------------------------------------------------------

/// Put the answer into the tab as one edit: over the selection, at the
/// caret, or into the cell.
fn accept(ui: &AppWindow, shell: &mut Shell) {
    let t = strings(shell);
    let form = ui.global::<InlineAi>();
    let Some(session) = &shell.inline_ai.session else {
        return;
    };
    if !session.done || !form.get_can_accept() {
        return;
    }
    let (id, purpose) = (session.tab, session.purpose);
    let clean = inline_ai::clean_answer(&session.answer);
    let fingerprint = session.fingerprint.clone();
    if shell.tabs.active_id() != Some(id) {
        close(ui, shell);
        return;
    }
    // An input method composing in the tab: not now.
    let composing = match shell.contents.get(&id) {
        Some(Content::Markdown(editor)) => editor.surface.is_composing(),
        Some(Content::Doc(tab)) => tab.view.is_composing(),
        Some(Content::Sheet(tab)) => tab.view.is_editing(),
        _ => false,
    };
    if composing {
        let words = if purpose == Purpose::Formula {
            t.editing_cell
        } else {
            t.composing
        };
        form.set_note(words.into());
        return;
    }
    let (tool, args) = match (purpose, &session.sheet) {
        (Purpose::Formula, Some((context, ..))) => {
            let formula = match inline_ai::formula_of(&clean) {
                Ok(formula) => formula,
                Err(problem) => {
                    form.set_note(
                        match problem {
                            inline_ai::FormulaProblem::NotFormula => t.not_formula,
                            inline_ai::FormulaProblem::Outside => t.outside,
                        }
                        .into(),
                    );
                    form.set_can_accept(false);
                    return;
                }
            };
            (
                "write_cells",
                json!({"sheet": context.sheet, "start": context.cell, "rows": [[formula]]}),
            )
        }
        _ => ("replace_selection", json!({"text": clean})),
    };
    match agent::run_on_document(ui, shell, id, tool, &args, fingerprint.as_deref()) {
        Ok(_) => close(ui, shell),
        Err(message) => {
            let words = if message == aster_tools::CHANGED_WHILE_ASKING {
                t.changed.to_owned()
            } else if message.contains("input method") {
                t.composing.to_owned()
            } else if message.contains("typing into a cell") {
                t.editing_cell.to_owned()
            } else {
                i18n::fill(t.failed, "message", &message)
            };
            form.set_note(words.into());
        }
    }
}

// --- The right-click menu --------------------------------------------------------

/// A right click in a Markdown or Word tab: a small menu with Cut, Copy,
/// Paste and "Ask AI…". Returns whether a menu was opened.
pub(crate) fn requested(ui: &AppWindow, shell: &mut Shell, x: f32, y: f32) -> bool {
    if ui.get_dialog_kind() != 0 || shell.inline_ai.session.is_some() {
        return false;
    }
    let editable = ui.get_can_save();
    let composing = match shell.active_content() {
        Some(Content::Markdown(editor)) => {
            if !editor.view_mode.shows_source() {
                return false;
            }
            editor.surface.is_composing()
        }
        Some(Content::Doc(tab)) => tab.view.is_composing(),
        _ => return false,
    };
    let strings = shell.language.strings();
    let row = |label: &str, action: i32, enabled: bool| ContextEntry {
        label: label.into(),
        action,
        enabled,
        rule: false,
    };
    let rows = vec![
        row(strings.menu_cut, 1, editable && !composing),
        row(strings.menu_copy, 2, !composing),
        row(strings.menu_paste, 3, editable && !composing),
        ContextEntry {
            label: "".into(),
            action: 0,
            enabled: false,
            rule: true,
        },
        row(strings_ask(shell), ASK_ROW, editable && !composing),
        row(
            i18n_inline::text(shell.language).menu_ask_caret,
            ASK_AT_CARET_ROW,
            editable && !composing,
        ),
    ];
    let form = ui.global::<ContextForm>();
    form.set_entries(ModelRc::new(VecModel::from(rows)));
    form.set_x(x);
    form.set_y(y);
    ui.invoke_show_context();
    true
}

/// The words of the "Ask AI…" row.
pub(crate) fn strings_ask(shell: &Shell) -> &'static str {
    strings(shell).menu_ask
}

/// "Ask AI…" of the right-click menu: the assistant's panel opens with the
/// selection as a chip above its input (the person can take it off), and
/// the input stays empty for the question.
fn ask_in_panel(ui: &AppWindow, shell: &mut Shell) {
    let selected = match shell.active_content() {
        Some(Content::Markdown(editor)) => {
            let range = editor.document.selection().range();
            editor
                .document
                .text()
                .byte_slice(range)
                .chars()
                .take(MAX_QUOTE_CHARS + 1)
                .collect::<String>()
        }
        Some(Content::Doc(tab)) => tab.view.selected_text(),
        Some(Content::Slides(tab)) => aster_shell::slide_tools::context_of(tab).1,
        _ => String::new(),
    };
    ui.set_assistant_open(true);
    crate::agent::pin_selection(ui, shell, &selected);
    ui.set_ai_focus_count(ui.get_ai_focus_count() + 1);
}

// --- Word ------------------------------------------------------------------------

/// A Word document around its caret or selection.
fn word_surround(tab: &aster_shell::writer_tab::DocTab) -> Surround {
    let view = &tab.view;
    let Some(caret) = view.caret().cloned() else {
        return Surround::default();
    };
    let (first, last) = match view.selection() {
        Some((a, b)) if a.path.story == b.path.story => {
            if a <= b {
                (a.clone(), b.clone())
            } else {
                (b.clone(), a.clone())
            }
        }
        _ => (caret.clone(), caret),
    };
    let list = view.document().paragraphs_in(first.path.story);
    let paragraphs: Vec<String> = list.iter().map(|(_, p)| p.text()).collect();
    let index = |pos: &aster_writer::Pos| list.iter().position(|(path, _)| *path == pos.path);
    let (Some(i), Some(j)) = (index(&first), index(&last)) else {
        return Surround::default();
    };
    let selected = view.selected_text();
    let mut surround = inline_ai::paragraph_surround(
        &paragraphs,
        (i, first.offset),
        (j, last.offset),
        (!selected.is_empty()).then_some(selected),
    );
    // A picture or note reference stands in the text as one placeholder.
    surround.before = surround.before.replace('\u{FFFC}', "");
    surround.after = surround.after.replace('\u{FFFC}', "");
    surround
}
