//! Binds the activity page and the MCP client list to the window: the
//! words, the rows of the audit log (read through `aster_shell::activity`),
//! the connected clients and the snippets that connect other programs. The
//! log's own state lives in the assistant (`agent::with_activity`); the
//! page reads it again each time it is entered, and a page of earlier
//! records is added only when asked for.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use aster_mcp::{McpClient, Snippet, SnippetClient, SnippetFormat};
use aster_shell::activity::{ActivityView, client_rows};
use aster_shell::i18n::{Language, fill};
use aster_shell::i18n_activity::{self, ActivityText};
use slint::{ComponentHandle, SharedString};

use crate::{ActivityRow, ActivityState, AppWindow, McpClientRow, Shell, SnippetRow, agent, model};

/// The page's callbacks.
pub(crate) fn connect(ui: &AppWindow, shell: &Rc<RefCell<Shell>>) {
    macro_rules! on {
        ($setter:ident, |$ui:ident, $shell:ident $(, $arg:ident)*| $body:block) => {{
            let shell = shell.clone();
            let weak = ui.as_weak();
            ui.global::<ActivityState>().$setter(move |$($arg),*| {
                let (Some($ui), Ok(mut $shell)) = (weak.upgrade(), shell.try_borrow_mut()) else {
                    return;
                };
                let $shell = &mut *$shell;
                $body
            });
        }};
    }
    on!(on_opened, |ui, shell| {
        agent::with_activity(shell, ActivityView::reload);
        show(&ui, shell);
    });
    on!(on_pick_who, |ui, shell, index| {
        if let Ok(index) = usize::try_from(index) {
            agent::with_activity(shell, |view| view.set_who(index));
        }
        show(&ui, shell);
    });
    on!(on_pick_outcome, |ui, shell, index| {
        if let Ok(index) = usize::try_from(index) {
            agent::with_activity(shell, |view| view.set_outcome(index));
        }
        show(&ui, shell);
    });
    on!(on_more, |ui, shell| {
        agent::with_activity(shell, ActivityView::more);
        show(&ui, shell);
    });
    on!(on_reveal, |ui, shell| {
        let mut path = None;
        agent::with_activity(shell, |view| path = view.path().cloned());
        if let Some(path) = path {
            crate::reveal(&ui, path);
        }
    });
    on!(on_copy_text, |ui, _shell, text| {
        ui.invoke_copy_to_clipboard(text);
    });
}

/// Put the log as read so far into the page.
pub(crate) fn show(ui: &AppWindow, shell: &mut Shell) {
    let language = shell.language;
    agent::with_activity(shell, |view| fill_page(ui, language, view));
}

fn fill_page(ui: &AppWindow, language: Language, view: &ActivityView) {
    let state = ui.global::<ActivityState>();
    let rows = view
        .rows()
        .into_iter()
        .map(|row| ActivityRow {
            time: row.time.into(),
            who: row.who.into(),
            tool: row.tool.into(),
            document: row.document.into(),
            outcome: row.outcome as i32,
        })
        .collect();
    state.set_rows(model(rows));
    state.set_has_more(view.has_more());
    set_labels(&state, language, view);
}

/// The words, and what depends on them: the filter names and the note
/// under the list. Cheap; done whenever the window refreshes.
fn set_labels(state: &ActivityState<'_>, language: Language, view: &ActivityView) {
    let text = i18n_activity::text(language);
    state.set_title(text.title.into());
    state.set_open_folder(text.open_folder.into());
    state.set_who_label(text.who_label.into());
    state.set_outcome_label(text.outcome_label.into());
    state.set_load_more(text.load_more.into());
    state.set_privacy(text.privacy.into());
    state.set_copy(text.copy.into());
    state.set_who_names(model(strings(view.who_names(text))));
    state.set_who_index(view.who_index() as i32);
    state.set_outcome_names(model(strings(ActivityView::outcome_names(text))));
    state.set_outcome_index(view.outcome_index() as i32);
    state.set_note(view.note(text).into());
    state.set_has_log(view.has_log());
}

fn strings(names: Vec<String>) -> Vec<SharedString> {
    names.into_iter().map(SharedString::from).collect()
}

/// The words and filter names again, for a change of language or any other
/// refresh of the window; the rows are left as they are.
pub(crate) fn refresh_labels_of(ui: &AppWindow, language: Language, view: &ActivityView) {
    set_labels(&ui.global::<ActivityState>(), language, view);
}

/// The connected MCP clients and the snippets for the bridge at `bridge`
/// (`None` if the program cannot tell where it is).
pub(crate) fn show_mcp(
    ui: &AppWindow,
    language: Language,
    clients: &[McpClient],
    bridge: Option<&Path>,
) {
    let text = i18n_activity::text(language);
    let state = ui.global::<ActivityState>();
    state.set_clients(model(
        client_rows(text, clients)
            .into_iter()
            .map(|row| McpClientRow {
                title: row.title.into(),
                connection: row.connection.into(),
                activity: row.activity.into(),
            })
            .collect(),
    ));
    let snippets = bridge
        .map(|bridge| {
            aster_mcp::snippets(bridge)
                .into_iter()
                .map(|snippet| SnippetRow {
                    label: snippet_label(text, &snippet).into(),
                    text: snippet.text.into(),
                })
                .collect()
        })
        .unwrap_or_default();
    state.set_snippets(model(snippets));
}

/// "Claude Desktop · Goes into …": the client is a name, the rest words.
fn snippet_label(text: &ActivityText, snippet: &Snippet) -> String {
    let client = match snippet.client {
        SnippetClient::ClaudeDesktop => "Claude Desktop",
        SnippetClient::ClaudeCode => "Claude Code",
        SnippetClient::Cursor => "Cursor",
        SnippetClient::Codex => "Codex",
    };
    let how = match snippet.format {
        SnippetFormat::Command => text.snippet_command.to_owned(),
        SnippetFormat::Json | SnippetFormat::Toml => {
            fill(text.snippet_in_file, "file", snippet.file)
        }
    };
    format!("{client} · {how}")
}
