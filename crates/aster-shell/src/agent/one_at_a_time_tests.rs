//! Two changes to one document in one reply of the model, as a real model
//! sends them:
//! the assistant runs a reply's calls side by side, but the invoker asks
//! about and makes the changes to one document one at a time, so both
//! approvals hold and neither is "changed while asking".

use super::bridge::window;
use super::e2e_tests::{read, says, turn, undo};
use super::*;
use aster_ai::ContentBlock;
use aster_shell::i18n::Language;
use aster_shell::theme::ThemeMode;

/// One reply with several tool calls (the ids differ).
fn calls_of(calls: Vec<(&str, Value)>) -> Vec<ContentBlock> {
    calls
        .into_iter()
        .enumerate()
        .map(|(index, (name, input))| ContentBlock::ToolUse {
            id: format!("call-{index}"),
            name: name.into(),
            input,
            raw_input: None,
        })
        .collect()
}

#[test]
fn two_rules_in_one_reply_are_both_asked_about_allowed_and_made() {
    let ui = window();
    let mut shell = Shell::new(ThemeMode::Light, Language::En);
    let id = shell.open_untitled(DocKind::Sheets);
    after_tab_change(&ui, &mut shell);
    let sheet = read(&ui, &mut shell, id, "read_sheet", json!({}))["sheet"]
        .as_str()
        .unwrap()
        .to_owned();
    let doc = id.0.to_string();
    run_on_document(
        &ui,
        &mut shell,
        id,
        "write_cells",
        &json!({"document": doc, "sheet": sheet, "start": "A1",
                "rows": [["Item", "Sold"], ["Tea", 3], ["Cake", 12], ["Jam", 7]]}),
        None,
    )
    .unwrap();
    let outcome = turn(
        &mut shell,
        &[(id, Level::Ask)],
        vec![
            calls_of(vec![
                (
                    "conditional_format",
                    json!({"document": doc, "sheet": sheet, "op": "add", "range": "B2:B4",
                           "kind": "rank", "rank": 1}),
                ),
                (
                    "conditional_format",
                    json!({"document": doc, "sheet": sheet, "op": "add", "range": "B2:B4",
                           "kind": "rank", "rank": 1, "bottom": true}),
                ),
            ]),
            says("Marked the largest and the smallest."),
        ],
        Approval::Allow,
        None,
        None,
    );
    assert_eq!(outcome.end.unwrap(), aster_ai::TurnEnd::Finished);
    assert_eq!(outcome.requests.len(), 2);
    assert_eq!(outcome.results.len(), 2, "{:?}", outcome.results);
    assert!(
        outcome.results.iter().all(|(_, error)| !error),
        "{:?}",
        outcome.results
    );
    assert!(outcome.audit.iter().all(|r| r.ok), "{:?}", outcome.audit);
    let rules = |shell: &mut Shell| {
        read(&ui, shell, id, "read_sheet", json!({"include": ["rules"]}))["rules"]
            .as_array()
            .unwrap()
            .len()
    };
    assert_eq!(rules(&mut shell), 2);
    // Each rule is its own undo step.
    undo(&mut shell);
    assert_eq!(rules(&mut shell), 1);
    undo(&mut shell);
    assert_eq!(rules(&mut shell), 0);
}

#[test]
fn two_line_edits_in_one_reply_are_made_in_turn_the_second_against_the_new_text() {
    let ui = window();
    let mut shell = Shell::new(ThemeMode::Light, Language::En);
    let id = shell.open_untitled(DocKind::Markdown);
    shell
        .markdown(id)
        .unwrap()
        .apply_external(0..0, "a\nb\nc\n", Selection::caret(0))
        .unwrap();
    after_tab_change(&ui, &mut shell);
    let doc = id.0.to_string();
    let outcome = turn(
        &mut shell,
        &[(id, Level::Ask)],
        vec![
            calls_of(vec![
                (
                    "replace_lines",
                    json!({"document": doc, "start_line": 1, "end_line": 1, "text": "X1\nX2"}),
                ),
                (
                    "replace_lines",
                    json!({"document": doc, "start_line": 3, "end_line": 3, "text": "C"}),
                ),
            ]),
            says("Done."),
        ],
        Approval::Allow,
        None,
        None,
    );
    assert_eq!(outcome.requests.len(), 2);
    assert!(
        outcome.results.iter().all(|(_, error)| !error),
        "{:?}",
        outcome.results
    );
    // The two calls run side by side and either may take the document
    // first. Whichever comes second named its line in the old text, but its
    // card was made against the text after the first change, and that is
    // what it showed and what it changed.
    let text = |shell: &mut Shell| shell.markdown(id).unwrap().document.text().to_string();
    let after_both = text(&mut shell);
    let after_first = match after_both.as_str() {
        // Line 1 first: line 3 is now "b".
        "X1\nX2\nC\nc\n" => "X1\nX2\nb\nc\n",
        // Line 3 first: line 1 is still "a".
        "X1\nX2\nb\nC\n" => "a\nb\nC\n",
        other => panic!("unexpected text {other:?}"),
    };
    // Each change is its own undo step.
    undo(&mut shell);
    assert_eq!(text(&mut shell), after_first);
    undo(&mut shell);
    assert_eq!(text(&mut shell), "a\nb\nc\n");
}
