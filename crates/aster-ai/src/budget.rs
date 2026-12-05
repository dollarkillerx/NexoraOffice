//! Fitting a request to the context budget of a provider.
//!
//! Local models often run with 4k to 32k tokens of context. A request
//! carries the system prompt, the tool list, the history and room for the
//! reply; when that is too much the server either refuses (an opaque
//! error) or, worse, silently drops the start of it, which is the system
//! prompt. So before every request the history is fitted to the budget:
//!
//! 1. the system prompt, the tool list and the user's latest message always
//!    stay as they are;
//! 2. tool results older than the latest message are shortened first (the
//!    head is kept, with a note of how much was left out), then the results
//!    of the turn that is running, oldest first;
//! 3. then the oldest turns are dropped whole, a turn being a user message
//!    with text and everything the assistant and the tools answered up to
//!    the next one, so a tool call never loses its result or the other way
//!    round;
//! 4. last, the running turn's results are cut hard;
//! 5. if that is still too much the request is not sent:
//!    [`AiError::ContextTooSmall`].
//!
//! Sizes are estimated at one token per three bytes of UTF-8 for any text:
//! about one token per Chinese, Japanese or Korean character, and for
//! English a third more than real, which errs on the side of fitting. The
//! stored conversation is never changed; only the copy that is sent.

use crate::conversation::{ContentBlock, Message, Role};
use crate::error::AiError;
use crate::provider::ToolDef;

/// Bytes per estimated token.
pub const BYTES_PER_TOKEN: u64 = 3;

/// What is kept of an older tool result, in characters.
const KEEP_OLD: usize = 400;
/// What is kept of a result of the running turn at the first pass.
const KEEP_RUNNING: usize = 3000;
/// What is kept of a result of the running turn at the last pass.
const KEEP_LAST: usize = 300;
/// Room that must be left for the history, below which a request is not
/// worth sending, in tokens.
const MIN_ROOM_TOKENS: u64 = 256;
/// A message's own cost on the wire (role, separators), in bytes.
const MESSAGE_OVERHEAD: u64 = 12;

/// The estimate for `bytes` of text, in tokens.
pub fn tokens_for(bytes: u64) -> u64 {
    bytes.div_ceil(BYTES_PER_TOKEN)
}

/// The size of the tool list as it goes on the wire, in bytes.
pub fn tools_bytes(tools: &[ToolDef]) -> u64 {
    tools
        .iter()
        .map(|tool| {
            (tool.name.len() + tool.description.len() + tool.schema.to_string().len() + 40) as u64
        })
        .sum()
}

fn block_bytes(block: &ContentBlock) -> u64 {
    (match block {
        ContentBlock::Text { text } => text.len(),
        ContentBlock::ToolUse {
            name,
            input,
            raw_input,
            id,
        } => {
            id.len()
                + name.len()
                + raw_input
                    .as_ref()
                    .map_or_else(|| input.to_string().len(), String::len)
        }
        ContentBlock::ToolResult {
            text, tool_use_id, ..
        } => text.len() + tool_use_id.len(),
        ContentBlock::Opaque { block, .. } => block.to_string().len(),
    }) as u64
}

fn message_bytes(message: &Message) -> u64 {
    MESSAGE_OVERHEAD + message.content.iter().map(block_bytes).sum::<u64>()
}

/// What [`fit`] did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fitted {
    pub messages: Vec<Message>,
    /// Tool results that were shortened.
    pub shortened: usize,
    /// Messages dropped from the start.
    pub dropped: usize,
}

fn has_text(message: &Message) -> bool {
    message.role == Role::User
        && message
            .content
            .iter()
            .any(|block| matches!(block, ContentBlock::Text { .. }))
}

/// `text` cut to its first `keep` characters and a note, or `None` when
/// that would not make it shorter.
fn shortened(text: &str, keep: usize) -> Option<String> {
    let chars = text.chars().count();
    if chars <= keep + 80 {
        return None;
    }
    let head: String = text.chars().take(keep).collect();
    Some(format!(
        "{head}\n…shortened: {} characters left out",
        chars - keep
    ))
}

/// Shorten the tool results of `messages[range]`, oldest first, to `keep`
/// characters each, until `total` is at most `room` (bytes).
fn shorten_results(
    messages: &mut [Message],
    range: std::ops::Range<usize>,
    keep: usize,
    total: &mut u64,
    room: u64,
    count: &mut usize,
) {
    for message in &mut messages[range] {
        for block in &mut message.content {
            if *total <= room {
                return;
            }
            if let ContentBlock::ToolResult { text, .. } = block
                && let Some(short) = shortened(text, keep)
            {
                *total -= (text.len() - short.len()) as u64;
                *text = short;
                *count += 1;
            }
        }
    }
}

/// Drop tool results that answer calls no longer there (the assistant
/// message before them was dropped), and a first message left empty.
fn drop_orphans(messages: &mut Vec<Message>) {
    if let Some(first) = messages.first_mut() {
        first
            .content
            .retain(|block| !matches!(block, ContentBlock::ToolResult { .. }));
    }
    if messages.first().is_some_and(|m| m.content.is_empty()) {
        messages.remove(0);
    }
}

/// Fit `messages` to `budget_tokens`, of which `reserve_tokens` stay free
/// for the reply, after the system prompt and the tool list.
pub fn fit(
    system: &str,
    tools: &[ToolDef],
    messages: &[Message],
    budget_tokens: u64,
    reserve_tokens: u64,
) -> Result<Fitted, AiError> {
    let fixed = system.len() as u64 + tools_bytes(tools);
    let available = budget_tokens.saturating_sub(reserve_tokens) * BYTES_PER_TOKEN;
    let too_small = |needed_bytes: u64| AiError::ContextTooSmall {
        needed_tokens: tokens_for(needed_bytes) + reserve_tokens,
        budget_tokens,
    };
    let minimum_room = MIN_ROOM_TOKENS * BYTES_PER_TOKEN;
    if available < fixed + minimum_room {
        return Err(too_small(fixed + minimum_room));
    }
    let room = available - fixed;
    let mut fitted = Fitted {
        messages: messages.to_vec(),
        ..Fitted::default()
    };
    let mut total: u64 = fitted.messages.iter().map(message_bytes).sum();
    if total <= room {
        return Ok(fitted);
    }
    let latest = fitted.messages.iter().rposition(has_text).unwrap_or(0);
    // Older results, then the running turn's.
    shorten_results(
        &mut fitted.messages,
        0..latest,
        KEEP_OLD,
        &mut total,
        room,
        &mut fitted.shortened,
    );
    let end = fitted.messages.len();
    shorten_results(
        &mut fitted.messages,
        latest..end,
        KEEP_RUNNING,
        &mut total,
        room,
        &mut fitted.shortened,
    );
    // Whole turns, the oldest first, never the latest.
    while total > room {
        let latest = fitted.messages.iter().rposition(has_text).unwrap_or(0);
        let next = fitted.messages[1..latest + 1]
            .iter()
            .position(has_text)
            .map(|at| at + 1)
            .filter(|&at| at <= latest);
        let Some(cut) = next else { break };
        total -= fitted.messages[..cut]
            .iter()
            .map(message_bytes)
            .sum::<u64>();
        fitted.messages.drain(..cut);
        fitted.dropped += cut;
        // The message now first may answer calls that were dropped.
        let before = fitted.messages.first().map_or(0, message_bytes);
        drop_orphans(&mut fitted.messages);
        let after = fitted.messages.first().map_or(0, message_bytes);
        if fitted.messages.is_empty() {
            total = 0;
        } else {
            total -= before.saturating_sub(after);
        }
    }
    if total > room {
        let end = fitted.messages.len();
        shorten_results(
            &mut fitted.messages,
            0..end,
            KEEP_LAST,
            &mut total,
            room,
            &mut fitted.shortened,
        );
    }
    if total > room {
        return Err(too_small(fixed + total));
    }
    Ok(fitted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn user(text: &str) -> Message {
        Message::user(vec![ContentBlock::text(text)])
    }

    fn call(id: &str) -> Message {
        Message::assistant(vec![ContentBlock::ToolUse {
            id: id.into(),
            name: "read_document".into(),
            input: json!({"document": "1"}),
            raw_input: None,
        }])
    }

    fn result(id: &str, text: &str) -> Message {
        Message::user(vec![ContentBlock::ToolResult {
            tool_use_id: id.into(),
            text: text.into(),
            is_error: false,
        }])
    }

    fn pairs_are_whole(messages: &[Message]) -> bool {
        let mut open: Vec<String> = Vec::new();
        for message in messages {
            for block in &message.content {
                match block {
                    ContentBlock::ToolUse { id, .. } => open.push(id.clone()),
                    ContentBlock::ToolResult { tool_use_id, .. } => {
                        let Some(at) = open.iter().position(|id| id == tool_use_id) else {
                            return false;
                        };
                        open.remove(at);
                    }
                    _ => {}
                }
            }
        }
        open.is_empty()
    }

    #[test]
    fn a_history_that_fits_is_left_alone() {
        let history = vec![
            user("hello"),
            Message::assistant(vec![ContentBlock::text("hi")]),
        ];
        let fitted = fit("system", &[], &history, 4096, 512).unwrap();
        assert_eq!(fitted.messages, history);
        assert_eq!((fitted.shortened, fitted.dropped), (0, 0));
    }

    #[test]
    fn old_results_are_shortened_before_turns_are_dropped() {
        let big = "x".repeat(20_000);
        let history = vec![
            user("first"),
            call("a"),
            result("a", &big),
            Message::assistant(vec![ContentBlock::text("done")]),
            user("second"),
        ];
        // Room for about 3000 bytes of history.
        let fitted = fit("s", &[], &history, 1500, 500).unwrap();
        assert_eq!(fitted.dropped, 0);
        assert_eq!(fitted.shortened, 1);
        let ContentBlock::ToolResult { text, .. } = &fitted.messages[2].content[0] else {
            panic!()
        };
        assert!(text.starts_with("xxx"));
        assert!(
            text.contains("…shortened: 19600 characters left out"),
            "{text}"
        );
        assert_eq!(fitted.messages.last(), history.last());
    }

    #[test]
    fn the_oldest_turns_go_whole_and_pairs_stay_whole() {
        let mut history = Vec::new();
        for turn in 0..6 {
            history.push(user(&format!("question {turn} {}", "q".repeat(600))));
            history.push(call(&format!("c{turn}")));
            history.push(result(&format!("c{turn}"), &"r".repeat(300)));
            history.push(Message::assistant(vec![ContentBlock::text(
                "a".repeat(600),
            )]));
        }
        history.push(user("the last question"));
        let fitted = fit("s", &[], &history, 1400, 200).unwrap();
        assert!(fitted.dropped > 0);
        assert!(pairs_are_whole(&fitted.messages));
        assert!(has_text(&fitted.messages[0]));
        assert_eq!(fitted.messages.last(), history.last());
        // Dropped from the start, whole turns of four messages.
        assert_eq!(fitted.dropped % 4, 0);
    }

    #[test]
    fn what_does_not_fit_is_refused_not_sent() {
        let history = vec![user(&"z".repeat(50_000))];
        let error = fit("s", &[], &history, 4096, 1024).unwrap_err();
        assert_eq!(error.kind(), "context_too_small");
        // The system prompt and the tools alone may be too much.
        let tools = vec![ToolDef {
            name: "t".into(),
            description: "d".repeat(20_000),
            schema: json!({}),
        }];
        let error = fit("s", &tools, &[user("hi")], 4096, 1024).unwrap_err();
        assert_eq!(error.kind(), "context_too_small");
    }

    #[test]
    fn the_running_turn_keeps_its_calls_and_gets_shorter_results() {
        let history = vec![user("read it"), call("a"), result("a", &"w".repeat(30_000))];
        let fitted = fit("s", &[], &history, 2000, 500).unwrap();
        assert_eq!(fitted.messages.len(), 3);
        assert_eq!(fitted.shortened, 1);
        assert!(pairs_are_whole(&fitted.messages));
    }
}
