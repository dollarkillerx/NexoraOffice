//! What the assistant panel shows besides the model's words: answers as
//! Markdown blocks, tool calls as one row each, the chips of what the next
//! message carries, the card that asks for access to a document, the notice
//! before the first message to a provider, and the settings the panel gained
//! in batch 2 (the step limit, extra request headers, how the key is sent).
//!
//! The words come from `i18n_panel`, the Markdown reading from `chat_view`
//! (toolkit-free); this file binds them to the Slint models and to the
//! assistant's state. Everything that reaches the screen from the model, a
//! document or a server is data: it is shown as text, and a link is opened
//! only on the person's click and only when it is a web or mail address.

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use aster_ai::{ExtraHeader, HeaderProblem};
use aster_shell::chat_view;
use aster_shell::i18n::Language;
use aster_shell::i18n_panel::{self, PanelText};

use super::*;
use crate::{ChipItem, MdBlock, PanelState, ToolLine};

/// How often a streaming answer is read as Markdown again, at the most.
pub(super) const REPARSE_EVERY: Duration = Duration::from_millis(250);

/// The parts of the context the person took off for the next message.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Omit {
    pub document: bool,
    pub selection: bool,
    pub page: bool,
}

/// What the document in front would put in the next message.
#[derive(Clone, Debug, Default)]
pub(super) struct Gathered {
    pub doc: Option<DocChip>,
    /// The selected text, in characters.
    pub selection: Option<usize>,
    /// The selected cells of a workbook.
    pub cells: Option<String>,
    /// A PDF's page in front, from 1.
    pub page: Option<usize>,
    /// The document in front, when the assistant may not read it.
    pub off: Option<(TabId, String)>,
}

#[derive(Clone, Debug)]
pub(super) struct DocChip {
    pub title: String,
    pub level: Level,
}

/// A message waiting for an answer before it is sent.
pub(super) enum Pending {
    /// The first message to a provider: where the words go.
    FirstUse(String),
    /// A question about a document the assistant may not read: the message
    /// (its bubble is on screen), the document and the card's row.
    Access {
        text: String,
        tab: TabId,
        card_row: usize,
    },
}

/// One tool call on screen: its row, and its line when it was folded into
/// a group of reads.
pub(super) struct Call {
    pub row: usize,
    pub line: Option<usize>,
    pub name: String,
    pub state: i32,
}

/// The assistant's display state, kept apart from the conversation.
#[derive(Default)]
pub(super) struct View {
    pub omit: Omit,
    /// What the last message left out, for asking it again.
    pub last_omit: Omit,
    /// A selection sent with "Ask AI…": it goes with the next message
    /// unless the selection in the document says otherwise.
    pub pinned: Option<String>,
    pub pending: Option<Pending>,
    /// Documents the person said "no" to in this conversation.
    pub declined: HashSet<String>,
    /// Providers the first-use notice has been answered for in this run.
    pub informed: HashSet<String>,
    pub calls: HashMap<String, Call>,
    /// The row of the last read (or group of reads), while it is the last
    /// row: the next read joins it.
    pub read_run: Option<usize>,
    pub last_parse: Option<Instant>,
    pub parse_due: bool,
    pub timer_armed: bool,
    pub chips: Rc<VecModel<ChipItem>>,
    /// The "masked N" notice of the turn, and how many it counts.
    pub redacted_row: Option<usize>,
    pub redacted: usize,
    /// Some of the reply being shown was longer than the display reads.
    pub reply_clipped: bool,
    /// For the tests: no first-use notice.
    pub skip_first_use: bool,
}

impl View {
    /// A new conversation starts clean.
    pub(super) fn reset_chat(&mut self) {
        self.omit = Omit::default();
        self.last_omit = Omit::default();
        self.pinned = None;
        self.pending = None;
        self.declined.clear();
        self.calls.clear();
        self.read_run = None;
        self.last_parse = None;
        self.parse_due = false;
        self.redacted_row = None;
        self.redacted = 0;
        self.reply_clipped = false;
    }
}

pub(super) fn text(language: Language) -> &'static PanelText {
    i18n_panel::text(language)
}

// --- Answers as Markdown ---------------------------------------------------------

fn styled(markup: &str, plain: &str) -> slint::StyledText {
    slint::StyledText::from_markdown(markup)
        .unwrap_or_else(|_| slint::StyledText::from_plain_text(plain))
}

/// One display block as the Slint struct that draws it.
pub(crate) fn md_block(block: &chat_view::DisplayBlock) -> MdBlock {
    use chat_view::Kind;
    let (kind, level) = match block.kind {
        Kind::Paragraph => (0, 0),
        Kind::Heading(level) => (1, i32::from(level)),
        Kind::Code => (2, 0),
        Kind::Table => (3, 0),
        Kind::Rule => (4, 0),
    };
    MdBlock {
        kind,
        level,
        indent: i32::from(block.indent),
        quote: i32::from(block.quote),
        marker: block.marker.as_str().into(),
        styled: styled(&block.markup, &block.plain),
        code: block.shown.as_str().into(),
        full: block.code.as_str().into(),
        language: block.language.as_str().into(),
        columns: block.columns as i32,
        cells: ModelRc::new(VecModel::from(
            block
                .cells
                .iter()
                .map(|(markup, plain)| styled(markup, plain))
                .collect::<Vec<_>>(),
        )),
        right: ModelRc::new(VecModel::from(block.right_aligned.clone())),
    }
}

/// Put an answer's text and its Markdown blocks into a row. Returns
/// whether the display had to leave some of it out.
pub(crate) fn fill_reply(item: &mut ChatItem, text: &str) -> bool {
    let rendered = chat_view::render_markdown(text);
    item.text = text.into();
    item.blocks = ModelRc::new(VecModel::from(
        rendered.blocks.iter().map(md_block).collect::<Vec<_>>(),
    ));
    rendered.clipped
}

/// Put the streamed text into its row; read it as Markdown again at most
/// every [`REPARSE_EVERY`] unless `force`.
pub(super) fn flush_reply(ai: &mut Assistant, force: bool) {
    let Some(row) = ai.streaming else {
        return;
    };
    let Some(mut item) = ai.items.row_data(row) else {
        return;
    };
    let now = Instant::now();
    let due = force
        || ai
            .view
            .last_parse
            .is_none_or(|at| now.duration_since(at) >= REPARSE_EVERY);
    if due {
        if fill_reply(&mut item, &ai.streaming_text) {
            ai.view.reply_clipped = true;
        }
        ai.view.last_parse = Some(now);
        ai.view.parse_due = false;
    } else {
        item.text = ai.streaming_text.as_str().into();
        ai.view.parse_due = true;
    }
    ai.items.set_row_data(row, item);
}

/// A trailing read of a streaming answer, when the last fragments came
/// faster than it is read: one timer at a time, which fires once.
pub(super) fn arm_reparse(ui: &AppWindow, ai: &mut Assistant) {
    if !ai.view.parse_due || ai.view.timer_armed {
        return;
    }
    ai.view.timer_armed = true;
    let weak = ui.as_weak();
    slint::Timer::single_shot(REPARSE_EVERY, move || {
        if let Some(ui) = weak.upgrade() {
            deliver(
                ui,
                Box::new(|_, shell| {
                    if let Some(ai) = &mut shell.ai {
                        ai.view.timer_armed = false;
                        flush_reply(ai, true);
                    }
                }),
            );
        }
    });
}

/// A reply that was cut for display says so once, when it is done.
pub(super) fn finish_reply(ai: &mut Assistant, language: Language) {
    if ai.view.reply_clipped {
        ai.view.reply_clipped = false;
        ai.push(4, text(language).reply_clipped.to_owned(), String::new(), 0);
    }
}

// --- Tool rows -----------------------------------------------------------------------

fn tag_of(language: Language, state: i32) -> &'static str {
    let t = text(language);
    match state {
        0 => t.tag_running,
        2 => t.tag_failed,
        3 => t.tag_waiting,
        4 => t.tag_denied,
        5 => t.tag_queued,
        _ => t.tag_done,
    }
}

/// How a group of calls stands: waiting if one waits, running if one runs,
/// queued behind another call, then failed, declined, done.
fn group_state(states: impl Iterator<Item = i32>) -> i32 {
    let states: Vec<i32> = states.collect();
    for first in [3, 0, 5, 2, 4] {
        if states.contains(&first) {
            return first;
        }
    }
    1
}

fn line_of(item: &ChatItem, state: i32) -> ToolLine {
    ToolLine {
        title: item.title.clone(),
        summary: item.summary.clone(),
        state,
    }
}

/// A tool call starts: a row of its own, or, when it only reads and the
/// last row is a read too, a line in a group.
pub(super) fn tool_started(
    ai: &mut Assistant,
    language: Language,
    id: String,
    name: String,
    input: &Value,
    document: Option<&str>,
) {
    let title = i18n_panel::tool_title(language, &name)
        .unwrap_or(name.as_str())
        .to_owned();
    let path = input["path"].as_str().map(str::to_owned);
    let target = document.map(str::to_owned).or(path).unwrap_or_default();
    let summary = chat_view::summarize_args(input, document);
    let item = ChatItem {
        kind: 2,
        text: name.as_str().into(),
        detail: target.into(),
        state: 5,
        title: title.as_str().into(),
        tag: tag_of(language, 5).into(),
        summary: summary.as_str().into(),
        ..Default::default()
    };
    let rows = ai.items.row_count();
    let reads = tool_reads_only(&name);
    if reads
        && rows > 0
        && ai.view.read_run == Some(rows - 1)
        && let Some(mut head) = ai.items.row_data(rows - 1)
        && matches!(head.kind, 2 | 6)
    {
        let mut lines: Vec<ToolLine> = if head.kind == 6 {
            head.lines.iter().collect()
        } else {
            // The call that stood alone becomes the group's first line.
            for call in ai.view.calls.values_mut() {
                if call.row == rows - 1 {
                    call.line = Some(0);
                }
            }
            vec![line_of(&head, head.state)]
        };
        lines.push(line_of(&item, 5));
        let line = lines.len() - 1;
        let state = group_state(lines.iter().map(|l| l.state));
        head.kind = 6;
        head.title = i18n::fill(
            text(language).reads_folded,
            "count",
            &lines.len().to_string(),
        )
        .into();
        head.state = state;
        head.tag = tag_of(language, state).into();
        head.summary = SharedString::new();
        head.result = SharedString::new();
        head.lines = ModelRc::new(VecModel::from(lines));
        ai.items.set_row_data(rows - 1, head);
        ai.view.calls.insert(
            id,
            Call {
                row: rows - 1,
                line: Some(line),
                name,
                state: 5,
            },
        );
        return;
    }
    ai.items.push(item);
    ai.view.read_run = reads.then_some(rows);
    ai.view.calls.insert(
        id,
        Call {
            row: rows,
            line: None,
            name,
            state: 5,
        },
    );
}

/// Set the state of one call (and its group's), and its result.
fn set_call(ai: &mut Assistant, language: Language, id: &str, state: i32, result: Option<&str>) {
    let Some(call) = ai.view.calls.get_mut(id) else {
        return;
    };
    call.state = state;
    let (row, line) = (call.row, call.line);
    let Some(mut item) = ai.items.row_data(row) else {
        return;
    };
    match line {
        None => {
            item.state = state;
            item.tag = tag_of(language, state).into();
            if let Some(result) = result {
                item.result = chat_view::clip_result(result).into();
            }
        }
        Some(line) => {
            let mut lines: Vec<ToolLine> = item.lines.iter().collect();
            if let Some(entry) = lines.get_mut(line) {
                entry.state = state;
            }
            let group = group_state(lines.iter().map(|l| l.state));
            item.state = group;
            item.tag = tag_of(language, group).into();
            item.lines = ModelRc::new(VecModel::from(lines));
        }
    }
    ai.items.set_row_data(row, item);
}

/// A tool call finished: done, failed, or declined (the person said no at
/// the card, the policy level refused it, or nobody answered). A document
/// that changed while the person was asked is a failure, not a refusal.
pub(super) fn tool_finished(
    ai: &mut Assistant,
    language: Language,
    id: &str,
    result: &aster_tools::ToolResult,
) {
    let declined = ai.view.calls.get(id).is_some_and(|call| call.state == 4);
    let state = if declined || (result.is_error && aster_tools::is_refusal(&result.text)) {
        4
    } else if result.is_error {
        2
    } else {
        1
    };
    set_call(ai, language, id, state, Some(&result.text));
    ai.view.calls.remove(id);
}

/// A worker begins a call that was queued behind another on its document.
/// A call whose card is already on screen (the card can come first) stays
/// waiting for the answer.
pub(super) fn tool_running(ai: &mut Assistant, language: Language, id: &str) {
    if ai.view.calls.get(id).is_some_and(|call| call.state == 5) {
        set_call(ai, language, id, 0, None);
    }
}

/// A question about a call is on screen (waiting), or was answered
/// (running again, or declined).
pub(super) fn tool_asked(ai: &mut Assistant, language: Language, tool: &str, state: i32) {
    // A card can come before the event that says its call began.
    let from = |at: i32| {
        if state == 3 {
            at == 0 || at == 5
        } else {
            at == 3
        }
    };
    let id = ai
        .view
        .calls
        .iter()
        .filter(|(_, call)| call.name == tool && from(call.state))
        .min_by_key(|(_, call)| (call.state != 0, call.row, call.line))
        .map(|(id, _)| id.clone());
    if let Some(id) = id {
        set_call(ai, language, &id, state, None);
    }
}

// --- Notices -------------------------------------------------------------------------

/// "Masked N possible keys": one row for the whole turn, counting up.
pub(super) fn redacted(ai: &mut Assistant, language: Language, count: usize) {
    if count == 0 {
        return;
    }
    ai.view.redacted += count;
    let words = i18n::fill(
        text(language).notice_redacted,
        "count",
        &ai.view.redacted.to_string(),
    );
    if let Some(row) = ai.view.redacted_row
        && let Some(mut item) = ai.items.row_data(row)
        && item.kind == 4
    {
        item.text = words.into();
        ai.items.set_row_data(row, item);
        return;
    }
    ai.push(4, words, String::new(), 0);
    ai.view.redacted_row = Some(ai.items.row_count() - 1);
}

/// Mark which assistant texts are the answer of their turn: the last one
/// before the next question, with no tool call after it. The pieces the model said before a tool call
/// ("Let me look.") are plain; only the answer has the copy, insert and
/// replace actions. Rows are written only when the mark changes.
pub(super) fn mark_answers(ai: &Assistant) {
    let rows = ai.items.row_count();
    let mut turn_ends = true;
    for row in (0..rows).rev() {
        let Some(mut item) = ai.items.row_data(row) else {
            continue;
        };
        match item.kind {
            0 => turn_ends = true,
            1 => {
                if item.answer != turn_ends {
                    item.answer = turn_ends;
                    ai.items.set_row_data(row, item);
                }
                turn_ends = false;
            }
            // A tool call after a text: the text was said on the way.
            2 | 6 => turn_ends = false,
            _ => {}
        }
    }
}

/// A notice with a button (the step limit's "Continue").
pub(super) fn notice_with_action(
    ai: &mut Assistant,
    language: Language,
    words: String,
    detail: String,
) {
    ai.items.push(ChatItem {
        kind: 4,
        text: words.into(),
        detail: detail.into(),
        action: 1,
        action_text: text(language).notice_continue.into(),
        ..Default::default()
    });
}

/// The notice's button: send the word "continue".
pub(super) fn notice_action(ui: &AppWindow, shell: &mut Shell, action: i32) {
    if action == 1 {
        let word = text(shell.language).continue_word;
        // The button is used up: the row loses it.
        if let Some(ai) = &shell.ai {
            for row in 0..ai.items.row_count() {
                if let Some(mut item) = ai.items.row_data(row)
                    && item.action != 0
                {
                    item.action = 0;
                    ai.items.set_row_data(row, item);
                }
            }
        }
        send(ui, shell, word);
    }
}

// --- What the next message carries ---------------------------------------------------

fn level_bars(level: Level) -> i32 {
    match level {
        Level::Off => 0,
        Level::ReadOnly => 1,
        Level::Ask => 2,
        Level::Trusted => 3,
        Level::FullAccess => 4,
    }
}

fn level_name(language: Language, level: Level) -> &'static str {
    let strings = language.strings();
    match level {
        Level::Off => strings.level_off,
        Level::ReadOnly => strings.level_read_only,
        Level::Ask => strings.level_ask,
        Level::Trusted => strings.level_trusted,
        Level::FullAccess => strings.level_full,
    }
}

/// The chips for what `gathered` holds, in the order document, selection,
/// page.
fn chips_of(language: Language, gathered: &Gathered) -> Vec<ChipItem> {
    let t = text(language);
    let mut chips = Vec::new();
    if let Some(doc) = &gathered.doc {
        chips.push(ChipItem {
            kind: 0,
            label: doc.title.as_str().into(),
            level: level_bars(doc.level),
            level_name: level_name(language, doc.level).into(),
        });
    }
    let selection = match (&gathered.cells, gathered.selection) {
        (Some(cells), _) => Some(cells.clone()),
        (None, Some(count)) => Some(i18n::fill(t.chip_selection, "count", &count.to_string())),
        _ => None,
    };
    if let Some(label) = selection {
        chips.push(ChipItem {
            kind: 1,
            label: label.into(),
            level: 0,
            level_name: SharedString::new(),
        });
    }
    if let Some(page) = gathered.page {
        chips.push(ChipItem {
            kind: 2,
            label: i18n::fill(t.chip_page, "page", &page.to_string()).into(),
            level: 0,
            level_name: SharedString::new(),
        });
    }
    chips
}

/// The small labels under a sent message: the same as the chips it went
/// with.
pub(super) fn labels_of(language: Language, gathered: &Gathered) -> Vec<String> {
    chips_of(language, gathered)
        .into_iter()
        .map(|chip| {
            if chip.level > 0 {
                format!("{} · {}", chip.label, chip.level_name)
            } else {
                chip.label.to_string()
            }
        })
        .collect()
}

/// Apply what the person took off, and the selection sent with "Ask AI…",
/// to what the document in front gave.
pub(super) fn apply(
    ai: &Assistant,
    omit: &Omit,
    context: &mut TurnContext,
    gathered: &mut Gathered,
) {
    if omit.document {
        context.document_id = None;
        context.document_title = None;
        gathered.doc = None;
        gathered.page = None;
    }
    if omit.selection {
        context.selection = None;
        context.selected_cells = None;
        gathered.selection = None;
        gathered.cells = None;
    } else if context.selection.is_none()
        && context.selected_cells.is_none()
        && let Some(pinned) = ai.view.pinned.as_deref().filter(|p| !p.trim().is_empty())
    {
        gathered.selection = Some(pinned.chars().count());
        context.selection = Some(pinned.to_owned());
    }
}

/// Show the chips of what the next message would carry.
pub(crate) fn refresh_chips(ui: &AppWindow, shell: &mut Shell) {
    let language = shell.language;
    let Some(omit) = shell.ai.as_ref().map(|ai| ai.view.omit) else {
        return;
    };
    let (_, gathered) = gather(shell, &omit);
    let suggestions = suggestions_for(shell);
    let names = suggestion_names(shell, &suggestions);
    let Some(ai) = &shell.ai else {
        return;
    };
    ai.view.chips.set_vec(chips_of(language, &gathered));
    let state = ui.global::<PanelState>();
    state.set_chips(ModelRc::from(ai.view.chips.clone()));
    state.set_suggestions(ModelRc::new(VecModel::from(suggestions)));
    state.set_suggestion_names(ModelRc::new(VecModel::from(names)));
}

/// "Ask AI…": the selection goes with the next message as a chip, and the
/// input stays empty.
pub(crate) fn pin_selection(ui: &AppWindow, shell: &mut Shell, selected: &str) {
    if let Some(ai) = &mut shell.ai {
        let trimmed = selected.trim_matches(['\n', '\r']);
        ai.view.pinned = (!trimmed.trim().is_empty())
            .then(|| trimmed.chars().take(chat_view::MAX_SOURCE_BYTES).collect());
        ai.view.omit.selection = false;
    }
    refresh_chips(ui, shell);
}

fn remove_chip(ui: &AppWindow, shell: &mut Shell, index: i32) {
    let Some(ai) = &mut shell.ai else {
        return;
    };
    let Some(chip) = usize::try_from(index)
        .ok()
        .and_then(|index| ai.view.chips.row_data(index))
    else {
        return;
    };
    match chip.kind {
        0 => ai.view.omit.document = true,
        1 => {
            ai.view.omit.selection = true;
            ai.view.pinned = None;
        }
        _ => ai.view.omit.page = true,
    }
    refresh_chips(ui, shell);
}

/// Three quick actions that fit the document in front, for an empty
/// conversation.
fn suggestions_for(shell: &Shell) -> Vec<i32> {
    use aster_shell::quick_actions::{Quick, availability};
    let Some(kind) = shell.tabs.active().and_then(|tab| tool_kind(tab.kind)) else {
        return Vec::new();
    };
    Quick::ALL
        .iter()
        .filter(|action| availability(kind, **action).is_ok())
        .take(3)
        .map(|action| action.index() as i32)
        .collect()
}

/// The words of the suggestions: what the quick action buttons say on the
/// document in front (a workbook has its own five), the generic names
/// elsewhere.
fn suggestion_names(shell: &Shell, suggestions: &[i32]) -> Vec<SharedString> {
    let strings = shell.language.strings();
    let generic = [
        strings.ai_quick_rewrite,
        strings.ai_quick_proofread,
        strings.ai_quick_summarize,
        strings.ai_quick_continue,
        strings.ai_quick_translate,
    ];
    let own = shell
        .tabs
        .active()
        .and_then(|tab| tool_kind(tab.kind))
        .and_then(|kind| aster_shell::quick_actions::labels(shell.language, kind));
    suggestions
        .iter()
        .filter_map(|which| usize::try_from(*which).ok())
        .map(|which| {
            let name = own.as_ref().map_or(generic[which], |own| own[which]);
            SharedString::from(name)
        })
        .collect()
}

// --- The access card -------------------------------------------------------------------

/// Before a message is sent: the first-use notice, or the card that asks
/// for access to the document in front. True when the message waits for an
/// answer (and was not sent).
pub(super) fn gate(ui: &AppWindow, shell: &mut Shell, message: &str) -> bool {
    let language = shell.language;
    let strings = language.strings();
    let Some(ai) = &shell.ai else {
        return false;
    };
    if ai.cancel.is_some() {
        return false;
    }
    let Some(provider) = ai.settings.selected_provider().cloned() else {
        return false;
    };
    if ai.view.pending.is_some() {
        // One question at a time: what was typed goes back to the input.
        restore_input(ui, message);
        return true;
    }
    let t = text(language);
    let first_use = !ai.view.skip_first_use
        && !ai.view.informed.contains(&provider.id)
        && !crate::inline_ai_ui::notice_is_off(shell, &provider.id);
    if first_use {
        let name = crate::agent::provider_where(&provider, strings, t);
        let words = if aster_ai::is_loopback_url(&provider.base_url) {
            t.first_use_local
        } else {
            t.first_use
        };
        let words = i18n::fill(words, "provider", &name);
        if let Some(ai) = &mut shell.ai {
            ai.view.pending = Some(Pending::FirstUse(message.to_owned()));
        }
        let state = ui.global::<PanelState>();
        state.set_first_use_text(words.into());
        state.set_first_use_open(true);
        return true;
    }
    let omit = Omit::default();
    let (_, gathered) = gather(shell, &omit);
    let Some((tab, title)) = gathered.off else {
        return false;
    };
    let Some(ai) = &mut shell.ai else {
        return false;
    };
    if ai.view.declined.contains(&tab.0.to_string()) {
        return false;
    }
    // The question is on screen, then the card under it.
    ai.push(0, message.to_owned(), String::new(), 0);
    ai.items.push(ChatItem {
        kind: 7,
        title: t.card_title.into(),
        detail: i18n::fill(t.card_note, "name", &title).into(),
        ..Default::default()
    });
    ai.view.pending = Some(Pending::Access {
        text: message.to_owned(),
        tab,
        card_row: ai.items.row_count() - 1,
    });
    ai.view.read_run = None;
    true
}

/// Put text back in the panel's input.
fn restore_input(ui: &AppWindow, message: &str) {
    let state = ui.global::<PanelState>();
    state.set_restore_text(message.into());
    state.set_restore_count(state.get_restore_count() + 1);
}

/// The person's answer to the access card: 0 read-only, 1 ask before
/// changes, 2 not now. The level is set as the settings would set it, for
/// that document only, and the message goes out.
fn card_answer(ui: &AppWindow, shell: &mut Shell, _row: i32, choice: i32) {
    let Some(ai) = &mut shell.ai else {
        return;
    };
    let Some(Pending::Access {
        text,
        tab,
        card_row,
    }) = ai.view.pending.take()
    else {
        return;
    };
    if ai
        .items
        .row_data(card_row)
        .is_some_and(|item| item.kind == 7)
    {
        ai.items.remove(card_row);
    }
    match choice {
        0 | 1 => {
            let level = if choice == 0 {
                Level::ReadOnly
            } else {
                Level::Ask
            };
            if let Ok(mut policy) = ai.policy.lock() {
                policy.grant(&tab.0.to_string(), Some(level));
            }
        }
        _ => {
            ai.view.declined.insert(tab.0.to_string());
        }
    }
    refresh(ui, shell);
    begin(ui, shell, &text, Some(card_row.saturating_sub(1)));
}

/// The answer to the first-use notice: 0 continue, 1 do not ask again for
/// this provider, 2 cancel (the message goes back to the input).
fn first_use_answer(ui: &AppWindow, shell: &mut Shell, choice: i32) {
    let Some(provider) = shell
        .ai
        .as_ref()
        .and_then(|ai| ai.settings.selected_provider().map(|p| p.id.clone()))
    else {
        return;
    };
    let Some(ai) = &mut shell.ai else {
        return;
    };
    let Some(Pending::FirstUse(message)) = ai.view.pending.take() else {
        return;
    };
    ui.global::<PanelState>().set_first_use_open(false);
    match choice {
        2 => restore_input(ui, &message),
        _ => {
            ai.view.informed.insert(provider.clone());
            if choice == 1 {
                crate::inline_ai_ui::turn_notice_off(shell, &provider);
            }
            send(ui, shell, &message);
        }
    }
}

// --- Settings ------------------------------------------------------------------------

fn header_message(language: Language, problem: HeaderProblem) -> &'static str {
    let t = text(language);
    match problem {
        HeaderProblem::EmptyName | HeaderProblem::BadName => t.header_err_name,
        HeaderProblem::Reserved => t.header_err_reserved,
        HeaderProblem::BadValue => t.header_err_value,
        HeaderProblem::Duplicate => t.header_err_dup,
        HeaderProblem::TooMany => t.header_err_many,
    }
}

fn set_header_error(ui: &AppWindow, words: &str) {
    ui.global::<PanelState>().set_header_error(words.into());
}

/// The headers of the selected provider with their values from the key
/// store (blank where the store has none).
fn headers_with_values(ai: &Assistant, provider: &ProviderConfig) -> Vec<ExtraHeader> {
    aster_ai::with_header_values(provider, &*ai.keys).extra_headers
}

/// Keep `headers` (with values) in the key store and their names with the
/// provider. The headers go to the provider's own address only: it is
/// recorded now, as a key's is.
fn store_headers(ai: &mut Assistant, provider: &ProviderConfig, headers: &[ExtraHeader]) -> bool {
    let origin = aster_ai::url_origin(&provider.base_url);
    if !headers.is_empty() && origin.is_none() {
        return false;
    }
    if aster_ai::save_header_values(&*ai.keys, &provider.id, headers).is_err() {
        return false;
    }
    // The origin is recorded when nothing else is bound to it: a key that
    // is still stored for another address keeps its binding (and the
    // headers, which share it, are not sent until the key is saved again).
    let keyed = key_known(ai, &provider.id);
    if let Some(entry) = selected_mut(ai) {
        entry.extra_headers = headers
            .iter()
            .map(|header| ExtraHeader::new(&header.name, ""))
            .collect();
        if !headers.is_empty() && (entry.key_host.is_none() || !keyed) {
            entry.key_host = origin;
        }
    }
    save_settings(ai);
    true
}

fn add_header(ui: &AppWindow, shell: &mut Shell, name: &str, value: &str) {
    let language = shell.language;
    let (name, value) = (name.trim(), value.trim());
    let Some(ai) = &mut shell.ai else {
        return;
    };
    let Some(provider) = ai.settings.selected_provider().cloned() else {
        return;
    };
    let mut headers = headers_with_values(ai, &provider);
    headers.retain(|header| !header.name.eq_ignore_ascii_case(name));
    headers.push(ExtraHeader::new(name, value));
    let checked = aster_ai::check_header(name, value)
        .and_then(|()| aster_ai::check_headers(&headers, provider.key_header.as_deref()));
    if let Err(problem) = checked {
        set_header_error(ui, header_message(language, problem));
        return;
    }
    if store_headers(ai, &provider, &headers) {
        set_header_error(ui, "");
    } else {
        set_header_error(ui, text(language).header_err_store);
    }
    refresh(ui, shell);
}

fn remove_header(ui: &AppWindow, shell: &mut Shell, index: i32) {
    let Some(ai) = &mut shell.ai else {
        return;
    };
    let Some(provider) = ai.settings.selected_provider().cloned() else {
        return;
    };
    let mut headers = headers_with_values(ai, &provider);
    let Ok(index) = usize::try_from(index) else {
        return;
    };
    // The names are the provider's own list; a name whose value is gone is
    // still removed from it.
    let mut names: Vec<String> = provider
        .extra_headers
        .iter()
        .map(|header| header.name.clone())
        .collect();
    if index >= names.len() {
        return;
    }
    let gone = names.remove(index);
    headers.retain(|header| header.name != gone);
    if !store_headers(ai, &provider, &headers)
        && let Some(entry) = selected_mut(ai)
    {
        entry.extra_headers.retain(|header| header.name != gone);
        save_settings(ai);
    }
    set_header_error(ui, "");
    refresh(ui, shell);
}

/// How the key is sent: 0 as `Authorization: Bearer`, 1 in a header of
/// the given name.
fn set_key_send(ui: &AppWindow, shell: &mut Shell, mode: i32, name: &str) {
    let language = shell.language;
    let Some(ai) = &mut shell.ai else {
        return;
    };
    let Some(provider) = ai.settings.selected_provider().cloned() else {
        return;
    };
    let chosen = if mode == 1 { Some(name.trim()) } else { None };
    if let Some(name) = chosen {
        let others = provider.extra_headers.clone();
        let checked = aster_ai::check_header_name(name)
            .and_then(|()| aster_ai::check_headers(&others, Some(name)));
        if let Err(problem) = checked {
            set_header_error(ui, header_message(language, problem));
            return;
        }
    }
    if let Some(entry) = selected_mut(ai) {
        entry.key_header = chosen.map(str::to_owned);
        entry.verified = false;
    }
    save_settings(ai);
    set_header_error(ui, "");
    refresh(ui, shell);
}

fn set_max_steps(ui: &AppWindow, shell: &mut Shell, steps: i32) {
    if let Some(ai) = &mut shell.ai {
        ai.settings.max_steps = usize::try_from(steps)
            .unwrap_or(0)
            .clamp(1, aster_ai::MAX_STEPS_LIMIT);
        save_settings(ai);
    }
    refresh(ui, shell);
}

/// The settings the panel gained, shown for the selected provider.
pub(super) fn show_settings(ui: &AppWindow, ai: &Assistant) {
    let state = ui.global::<PanelState>();
    state.set_max_steps(ai.settings.max_steps as i32);
    let provider = ai.settings.selected_provider();
    state.set_headers(ModelRc::new(VecModel::from(
        provider
            .map(|p| {
                p.extra_headers
                    .iter()
                    .map(|header| SharedString::from(header.name.as_str()))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default(),
    )));
    let openai = provider.is_some_and(|p| p.kind != ProviderKind::Anthropic);
    state.set_key_send_shown(openai);
    state.set_key_send(i32::from(provider.is_some_and(|p| p.key_header.is_some())));
    state.set_key_header(
        provider
            .and_then(|p| p.key_header.clone())
            .unwrap_or_default()
            .into(),
    );
}

// --- The window --------------------------------------------------------------------

/// Put the panel's words, in the language of the interface, into the window.
pub(crate) fn install_text(ui: &AppWindow, language: Language) {
    let t = text(language);
    let inline = aster_shell::i18n_inline::text(language);
    let words = ui.global::<crate::PanelText>();
    words.set_chip_label(t.chip_label.into());
    words.set_chip_remove(t.chip_remove.into());
    words.set_tool_result(t.tool_result.into());
    words.set_card_read(t.card_read.into());
    words.set_card_ask(t.card_ask.into());
    words.set_card_no(t.card_no.into());
    words.set_empty_no_provider(t.empty_no_provider.into());
    words.set_empty_add_provider(t.empty_add_provider.into());
    words.set_empty_try(t.empty_try.into());
    words.set_first_continue(inline.notice_continue.into());
    words.set_first_never(inline.notice_never.into());
    words.set_first_cancel(inline.notice_cancel.into());
    words.set_max_steps(t.max_steps.into());
    words.set_max_steps_note(t.max_steps_note.into());
    words.set_headers_title(t.headers_title.into());
    words.set_headers_note(t.headers_note.into());
    words.set_header_name(t.header_name.into());
    words.set_header_value(t.header_value.into());
    words.set_header_add(t.header_add.into());
    words.set_header_remove(t.header_remove.into());
    words.set_header_hidden(t.header_hidden.into());
    words.set_key_send_title(t.key_send_title.into());
    words.set_key_send_bearer(t.key_send_bearer.into());
    words.set_key_send_header(t.key_send_header.into());
    words.set_key_header_hint(t.key_header_hint.into());
    words.set_menu_toggle(t.menu_toggle.into());
}

/// Connect the panel's callbacks.
pub(crate) fn connect(ui: &AppWindow, shell: &Rc<std::cell::RefCell<Shell>>) {
    let state = ui.global::<PanelState>();
    macro_rules! on {
        ($register:ident, |$ui:ident, $shell:ident $(, $arg:ident)*| $body:block) => {{
            let shell = shell.clone();
            let weak = ui.as_weak();
            state.$register(move |$($arg),*| {
                let (Some($ui), Ok(mut $shell)) = (weak.upgrade(), shell.try_borrow_mut()) else {
                    return;
                };
                let $shell = &mut *$shell;
                $body
            });
        }};
    }
    on!(on_remove_chip, |ui, shell, index| {
        remove_chip(&ui, shell, index);
    });
    on!(on_card_answer, |ui, shell, row, choice| {
        card_answer(&ui, shell, row, choice);
    });
    on!(on_notice_action, |ui, shell, action| {
        notice_action(&ui, shell, action);
    });
    on!(on_first_use_answer, |ui, shell, choice| {
        first_use_answer(&ui, shell, choice);
    });
    on!(on_set_max_steps, |ui, shell, steps| {
        set_max_steps(&ui, shell, steps);
    });
    on!(on_add_header, |ui, shell, name, value| {
        add_header(&ui, shell, name.as_str(), value.as_str());
    });
    on!(on_remove_header, |ui, shell, index| {
        remove_header(&ui, shell, index);
    });
    on!(on_set_key_send, |ui, shell, mode, name| {
        set_key_send(&ui, shell, mode, name.as_str());
    });
    on!(on_open_link, |ui, shell, url| {
        let _ = (&ui, &shell);
        if let Some(target) = chat_view::link_target(url.as_str()) {
            let _ = aster_platform::links::open(&target);
        }
    });
    on!(on_copy_code, |ui, shell, code| {
        let _ = &shell;
        ui.invoke_copy_to_clipboard(code);
    });
}
