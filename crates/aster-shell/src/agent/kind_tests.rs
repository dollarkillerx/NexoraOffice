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

/// What one request costs before any history: the system prompt, the note
/// and the tools offered, in the budget's own estimate.
fn fixed_cost(kinds: &[Kind], front: Option<Kind>, budget: u64, reserve: u64) -> u64 {
    aster_ai::offer(kinds, front, budget, reserve).fixed_tokens()
}

/// A server on this computer left at Auto: 8192 tokens, a quarter of which
/// is kept for the reply.
const LOCAL: (u64, u64) = (8_192, 2_048);

#[test]
fn the_tools_for_every_kind_leave_room_in_a_local_servers_default_context() {
    // With the prompt and the tools at most two thirds of what the reply
    // leaves, the conversation and some document text fit.
    let room = LOCAL.0 - LOCAL.1;
    let limit = room * 2 / 3;
    assert_eq!(limit, 4_096);
    for kind in Kind::ALL {
        let cost = fixed_cost(&[*kind], Some(*kind), LOCAL.0, LOCAL.1);
        println!("{kind:?}: {cost} tokens");
        assert!(cost <= limit, "{kind:?}: {cost} of {room}");
    }
    // Every kind in view: the tab in front decides, whichever it is.
    for front in Kind::ALL {
        let cost = fixed_cost(Kind::ALL, Some(*front), LOCAL.0, LOCAL.1);
        println!("all kinds, {front:?} in front: {cost} tokens");
        assert!(cost <= limit, "{front:?} in front: {cost} of {room}");
    }
    println!("none: {} tokens", fixed_cost(&[], None, LOCAL.0, LOCAL.1));
}

#[test]
fn a_large_context_still_offers_the_whole_set_for_the_kinds_in_view() {
    for kinds in [&[Kind::Word][..], &[Kind::Presentation], Kind::ALL] {
        let offer = aster_ai::offer(kinds, kinds.first().copied(), 131_072, 16_384);
        assert_eq!(offer.note, None);
        assert_eq!(
            offer.tools,
            aster_ai::tool_defs(aster_tools::tools_for(kinds))
        );
    }
}
