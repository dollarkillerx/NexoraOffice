//! The tools offered to the model follow the kinds of document it can see.

use super::*;
use aster_tools::Kind;

fn info(id: &str, kind: &str, path: Option<&str>) -> DocumentInfo {
    DocumentInfo {
        id: id.to_owned(),
        title: id.to_owned(),
        path: path.map(PathBuf::from),
        kind: kind.to_owned(),
        modified: false,
    }
}

fn names(kinds: &[Kind]) -> Vec<&'static str> {
    aster_tools::tools_for(kinds)
        .iter()
        .map(|tool| tool.name)
        .collect()
}

#[test]
fn only_documents_above_off_decide_the_kinds() {
    let mut policy = Policy::default();
    let documents = vec![
        info("1", "markdown", None),
        info("2", "word", None),
        info("3", "spreadsheet", None),
        info("4", "other", None),
        info("5", "word", None),
    ];
    // New documents are Off: the assistant sees nothing, and gets only the
    // file and app tools.
    let kinds = visible_kinds(&documents, &policy, "chat-1");
    assert!(kinds.is_empty());
    assert_eq!(
        names(&kinds),
        [
            "create_document",
            "list_documents",
            "list_folder",
            "open_file"
        ]
    );
    // Granting a Word document brings the Word tools, once however many.
    policy.grant("2", Some(Level::Ask));
    policy.grant("5", Some(Level::Ask));
    let kinds = visible_kinds(&documents, &policy, "chat-1");
    assert_eq!(kinds, [Kind::Word]);
    let tools = names(&kinds);
    assert!(tools.contains(&"read_word") && tools.contains(&"replace_paragraphs"));
    assert!(!tools.contains(&"read_sheet") && !tools.contains(&"read_slides"));
    assert!(!tools.contains(&"replace_lines"));
    // A workbook granted later: its tools join, the others stay.
    policy.grant("3", Some(Level::Ask));
    let kinds = visible_kinds(&documents, &policy, "chat-1");
    let grown = names(&kinds);
    assert!(grown.contains(&"read_sheet") && grown.contains(&"read_word"));
    assert!(grown.len() > tools.len());
    // A kind the tools do not know ("other") never counts.
    policy.grant("4", Some(Level::Ask));
    assert_eq!(visible_kinds(&documents, &policy, "chat-1"), kinds);
    // The order is the catalogue's, whatever the order of the documents.
    let mut reversed = documents.clone();
    reversed.reverse();
    assert_eq!(visible_kinds(&reversed, &policy, "chat-1"), kinds);
    assert!(
        aster_ai::tool_defs(aster_tools::tools_for(&kinds))
            .windows(2)
            .all(|pair| pair[0].name < pair[1].name)
    );
}

#[test]
fn a_document_the_conversation_made_counts_for_that_conversation_only() {
    let mut policy = Policy::default();
    policy.grant_creator("chat-1", "9", Level::Trusted);
    let documents = vec![info("9", "presentation", None)];
    assert_eq!(
        visible_kinds(&documents, &policy, "chat-1"),
        [Kind::Presentation]
    );
    assert!(visible_kinds(&documents, &policy, "chat-2").is_empty());
}
