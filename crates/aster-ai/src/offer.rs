//! Which tools to offer a model whose context is small.
//!
//! Every request carries the system prompt and the tool list before the
//! conversation and any document text. A model on this computer often has
//! 8192 tokens, a quarter of them kept for the reply, and the tools of one
//! Word document alone used to take more than all that was left. So the
//! offer follows the room there is, in three steps, the first that leaves
//! the conversation enough room being taken:
//!
//! 1. [`Scope::Full`]: every tool for the kinds of document in view (what
//!    a large context gets);
//! 2. [`Scope::Core`]: only the core tools of those kinds
//!    ([`aster_tools::Tier`]);
//! 3. [`Scope::CoreFront`]: the core tools of the kind of the tab in front
//!    only, plus the tools that serve every kind (list, open, create).
//!
//! "Enough room" is the fixed cost (prompt, note and tools, in the
//! estimate of [`crate::budget`]) being at most two thirds of what is left
//! after the reply's share: the other third is for the history and the
//! document text. When a smaller set is offered the system prompt gets a
//! sentence saying so (see [`crate::prompt::SMALL_CONTEXT_NOTE`]), so the
//! model does not call for tools it was not given and can tell the user how
//! to get them. Callers other than the built-in assistant (MCP) do not use
//! this: they get the whole catalogue.

use aster_tools::{Kind, ToolSpec};

use crate::budget::{tokens_for, tools_bytes};
use crate::prompt::{SMALL_CONTEXT_FRONT_NOTE, SMALL_CONTEXT_NOTE, SYSTEM_PROMPT};
use crate::provider::{ToolDef, tool_defs};

/// How much of the catalogue an offer holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Every tool for the kinds in view.
    Full,
    /// The core tools for the kinds in view.
    Core,
    /// The core tools for the kind in front.
    CoreFront,
}

/// The tools for one request and what to tell the model about them.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolOffer {
    pub tools: Vec<ToolDef>,
    /// A sentence for the end of the system prompt, when the offer is
    /// smaller than the catalogue allows.
    pub note: Option<&'static str>,
}

impl ToolOffer {
    /// A list without a note.
    pub fn all(tools: Vec<ToolDef>) -> Self {
        Self { tools, note: None }
    }

    /// The fixed cost of a request with this offer, in tokens: the system
    /// prompt, the note and the tools, before any message.
    pub fn fixed_tokens(&self) -> u64 {
        let note = self.note.map_or(0, |note| note.len() as u64 + 2);
        tokens_for(SYSTEM_PROMPT.len() as u64 + note + tools_bytes(&self.tools))
    }
}

/// What may be spent on the prompt and the tools before the conversation:
/// two thirds of the budget after the reply's share, in tokens.
pub fn fixed_limit(budget: u64, reserve: u64) -> u64 {
    budget.saturating_sub(reserve) * 2 / 3
}

/// The offer for a context of `budget` tokens of which `reserve` are kept
/// for the reply, when the documents in view are of `kinds` and the tab in
/// front is of kind `front` (if it is a document the model may see; else
/// the first of `kinds` stands in for it).
pub fn offer(kinds: &[Kind], front: Option<Kind>, budget: u64, reserve: u64) -> ToolOffer {
    offer_with_scope(kinds, front, budget, reserve).0
}

/// [`offer`] and the scope it took.
pub fn offer_with_scope(
    kinds: &[Kind],
    front: Option<Kind>,
    budget: u64,
    reserve: u64,
) -> (ToolOffer, Scope) {
    let limit = fixed_limit(budget, reserve);
    let full = aster_tools::tools_for(kinds);
    let plain = ToolOffer::all(tool_defs(full.iter().copied()));
    if plain.fixed_tokens() <= limit {
        return (plain, Scope::Full);
    }
    let core = aster_tools::core_tools_for(kinds);
    if core.len() == full.len() {
        // Nothing to leave out: the set is as small as it gets.
        return (plain, Scope::Full);
    }
    let note_for = |tools: &[&'static ToolSpec], note| ToolOffer {
        tools: tool_defs(tools.iter().copied()),
        note: Some(note),
    };
    let core_offer = note_for(&core, SMALL_CONTEXT_NOTE);
    if kinds.len() <= 1 || core_offer.fixed_tokens() <= limit {
        return (core_offer, Scope::Core);
    }
    let front = front
        .filter(|front| kinds.contains(front))
        .or_else(|| kinds.first().copied());
    let in_front: Vec<Kind> = front.into_iter().collect();
    let front_tools = aster_tools::core_tools_for(&in_front);
    (
        note_for(&front_tools, SMALL_CONTEXT_FRONT_NOTE),
        Scope::CoreFront,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a server on this computer left at Auto gets: 8192 tokens and a
    /// quarter of them for the reply.
    const LOCAL: (u64, u64) = (8_192, 2_048);

    fn names(offer: &ToolOffer) -> Vec<&str> {
        offer.tools.iter().map(|tool| tool.name.as_str()).collect()
    }

    /// The numbers the choices rest on: every tool's cost and the fixed cost
    /// of each kind and of all together, before and after the cut. Run with
    /// `--nocapture` to read them.
    #[test]
    fn the_cost_of_every_tool_and_kind_is_measured() {
        let mut rows: Vec<(u64, &str, &str)> = aster_tools::tools()
            .iter()
            .map(|spec| {
                let cost = tokens_for(tools_bytes(&tool_defs([spec])));
                let tier = match spec.tier {
                    aster_tools::Tier::Core => "core",
                    aster_tools::Tier::Extended => "extended",
                };
                (cost, spec.name, tier)
            })
            .collect();
        rows.sort_by(|a, b| b.cmp(a));
        for (cost, name, tier) in &rows {
            println!("{cost:5} {name:22} {tier}");
        }
        println!(
            "prompt {} tokens, notes {} and {}",
            tokens_for(SYSTEM_PROMPT.len() as u64),
            tokens_for(SMALL_CONTEXT_NOTE.len() as u64),
            tokens_for(SMALL_CONTEXT_FRONT_NOTE.len() as u64)
        );
        let full = |kinds: &[Kind]| ToolOffer::all(tool_defs(aster_tools::tools_for(kinds)));
        for kind in Kind::ALL {
            let (offer, scope) = offer_with_scope(&[*kind], Some(*kind), LOCAL.0, LOCAL.1);
            println!(
                "{kind:?}: full {} tokens, at 8192 {} ({scope:?})",
                full(&[*kind]).fixed_tokens(),
                offer.fixed_tokens()
            );
        }
        let (offer, scope) = offer_with_scope(Kind::ALL, Some(Kind::Word), LOCAL.0, LOCAL.1);
        println!(
            "all kinds: full {} tokens, at 8192 {} ({scope:?})",
            full(Kind::ALL).fixed_tokens(),
            offer.fixed_tokens()
        );
        let core_all = ToolOffer {
            tools: tool_defs(aster_tools::core_tools_for(Kind::ALL)),
            note: Some(SMALL_CONTEXT_NOTE),
        };
        println!("all kinds, core only: {} tokens", core_all.fixed_tokens());
    }

    #[test]
    fn a_local_servers_default_context_leaves_room_for_every_kind() {
        let limit = fixed_limit(LOCAL.0, LOCAL.1);
        assert_eq!(limit, 4_096);
        for kind in Kind::ALL {
            let offer = offer(&[*kind], Some(*kind), LOCAL.0, LOCAL.1);
            assert!(offer.fixed_tokens() <= limit, "{kind:?}");
            // The kind's own read and a way to find things are always there.
            assert!(!offer.tools.is_empty());
        }
        // Everything visible, with the Word tab in front.
        for front in Kind::ALL {
            let offer = offer(Kind::ALL, Some(*front), LOCAL.0, LOCAL.1);
            assert!(offer.fixed_tokens() <= limit, "front {front:?}");
        }
    }

    #[test]
    fn a_small_context_offers_the_core_tools_and_says_so() {
        let (word, scope) = offer_with_scope(&[Kind::Word], Some(Kind::Word), LOCAL.0, LOCAL.1);
        assert_eq!(scope, Scope::Core);
        assert_eq!(word.note, Some(SMALL_CONTEXT_NOTE));
        let word = names(&word);
        for core in ["read_word", "replace_paragraphs", "insert_paragraphs"] {
            assert!(word.contains(&core), "{core}");
        }
        for extended in ["format_text", "edit_table"] {
            assert!(!word.contains(&extended), "{extended}");
        }
        // A workbook has extended tools too: the main ones stay, the rest wait.
        let (sheet, scope) = offer_with_scope(
            &[Kind::Spreadsheet],
            Some(Kind::Spreadsheet),
            LOCAL.0,
            LOCAL.1,
        );
        assert_eq!((scope, sheet.note), (Scope::Core, Some(SMALL_CONTEXT_NOTE)));
        let sheet = names(&sheet);
        for core in ["read_sheet", "format_cells", "edit_sheet", "write_cells"] {
            assert!(sheet.contains(&core), "{core}");
        }
        for extended in ["edit_chart", "edit_data", "conditional_format"] {
            assert!(!sheet.contains(&extended), "{extended}");
        }
    }

    #[test]
    fn with_every_kind_in_view_a_small_context_follows_the_tab_in_front() {
        let (offer, scope) =
            offer_with_scope(Kind::ALL, Some(Kind::Presentation), LOCAL.0, LOCAL.1);
        assert_eq!(scope, Scope::CoreFront);
        assert_eq!(offer.note, Some(SMALL_CONTEXT_FRONT_NOTE));
        let tools = names(&offer);
        assert!(tools.contains(&"read_slides") && tools.contains(&"set_slide_text"));
        assert!(!tools.contains(&"read_word") && !tools.contains(&"write_cells"));
        // The tools for every kind stay.
        for always in ["list_documents", "open_file", "create_document"] {
            assert!(tools.contains(&always), "{always}");
        }
        // A front tab the model may not see is replaced by a kind it may.
        let (offer, _) = offer_with_scope(
            &[Kind::Word, Kind::Presentation],
            Some(Kind::Pdf),
            LOCAL.0,
            LOCAL.1,
        );
        assert!(names(&offer).contains(&"read_word"));
        let (offer, _) = offer_with_scope(Kind::ALL, None, LOCAL.0, LOCAL.1);
        assert!(names(&offer).contains(&"read_document"));
    }

    #[test]
    fn a_large_context_offers_every_tool_of_the_kinds_in_view() {
        for (budget, reserve) in [(131_072, 16_384), (32_768, 4_096), (65_536, 8_192)] {
            for kinds in [
                vec![Kind::Word],
                vec![Kind::Presentation],
                vec![Kind::Word, Kind::Spreadsheet],
                Kind::ALL.to_vec(),
            ] {
                let (offer, scope) =
                    offer_with_scope(&kinds, kinds.first().copied(), budget, reserve);
                assert_eq!(scope, Scope::Full, "{budget} {kinds:?}");
                assert_eq!(offer.note, None);
                let wanted = tool_defs(aster_tools::tools_for(&kinds));
                assert_eq!(offer.tools, wanted);
            }
        }
        // Nothing in view: the four tools that serve every kind.
        assert_eq!(
            names(&offer(&[], None, 8_192, 2_048)),
            [
                "create_document",
                "list_documents",
                "list_folder",
                "open_file"
            ]
        );
    }

    #[test]
    fn the_set_shrinks_as_the_context_does_and_never_grows_back() {
        // Along a falling budget the offer only gets smaller.
        let mut last = usize::MAX;
        for budget in [131_072u64, 65_536, 32_768, 16_384, 12_288, 8_192, 4_096] {
            let offer = offer(Kind::ALL, Some(Kind::Word), budget, budget / 4);
            assert!(offer.tools.len() <= last, "{budget}");
            last = offer.tools.len();
        }
    }
}
