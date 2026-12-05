//! The activity page and the MCP client list in the window: the page reads
//! a log it is pointed at, the filters and "load earlier" work through the
//! window's callbacks, and the snippets for the four clients are on the page.

use super::*;
use aster_shell::activity::ActivityView;
use aster_shell::i18n_activity;
use slint::Model;

fn line(time: u64, caller: &str, verdict: &str, ok: bool) -> String {
    serde_json::json!({"time": time, "caller": caller, "tool": "read_document",
        "document": "a.md", "verdict": verdict, "approval": null, "ok": ok,
        "error": null, "arguments": {}})
    .to_string()
}

#[test]
fn the_page_reads_the_log_and_filters_it() {
    let app = app();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tools.jsonl");
    let mut lines: Vec<String> = (1..=60)
        .map(|time| line(time, "ai:ollama/llama3", "allow", true))
        .collect();
    lines.push(line(100, "mcp:Cursor", "hidden", false));
    std::fs::write(&path, lines.join("\n") + "\n").unwrap();
    agent::with_activity(&mut app.shell.borrow_mut(), |view| {
        *view = ActivityView::new(Some(path));
    });
    let state = app.ui.global::<ActivityState>();
    let text = i18n_activity::text(app.shell.borrow().language);

    state.invoke_opened();
    assert_eq!(state.get_rows().row_count(), 50);
    let first = state.get_rows().row_data(0).unwrap();
    assert_eq!(first.who, "MCP · Cursor");
    assert_eq!(first.outcome, 3);
    assert!(state.get_has_more());
    assert_eq!(state.get_title(), text.title);
    assert_eq!(state.get_outcome_names().row_count(), 7);

    state.invoke_more();
    assert_eq!(state.get_rows().row_count(), 61);
    assert!(!state.get_has_more());

    // The client met in the log can be chosen.
    let names: Vec<String> = state
        .get_who_names()
        .iter()
        .map(|n| n.to_string())
        .collect();
    assert_eq!(names, [text.who_all, text.who_assistant, "MCP · Cursor"]);
    state.invoke_pick_who(2);
    assert_eq!(state.get_rows().row_count(), 1);
    assert_eq!(state.get_who_index(), 2);
    state.invoke_pick_who(0);
    state.invoke_pick_outcome(5);
    assert_eq!(state.get_rows().row_count(), 0);
    assert_eq!(state.get_note(), text.empty);
}

#[test]
fn the_mcp_page_has_a_snippet_for_each_client() {
    let app = app();
    agent::refresh(&app.ui, &mut app.shell.borrow_mut());
    let state = app.ui.global::<ActivityState>();
    let snippets: Vec<_> = state.get_snippets().iter().collect();
    // The bridge sits next to the test executable only in a full build; if
    // the program cannot tell, there are none and the status says so.
    if snippets.is_empty() {
        assert!(app.ui.get_mcp_status().to_string().contains("aster-mcp"));
        return;
    }
    let labels: Vec<String> = snippets.iter().map(|s| s.label.to_string()).collect();
    for client in ["Claude Desktop", "Claude Code", "Cursor", "Codex"] {
        assert!(labels.iter().any(|l| l.starts_with(client)), "{client}");
    }
    assert!(
        snippets
            .iter()
            .any(|s| s.text.contains("[mcp_servers.aster-office]"))
    );
    assert!(snippets.iter().all(|s| s.text.contains("aster-mcp")));
}
