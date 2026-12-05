//! The whole chain for each kind of document, without a window: a user
//! message, a scripted model that answers with a tool call, the policy that
//! asks, an approver that says yes (or no), the tool that changes a real
//! document (or reads a PDF) through the same host code the program uses,
//! the result that goes back to the model, and the model's final text. Only
//! two things differ from the program: the model is a script (no network, no
//! provider) and the interface thread's work is carried out by the test's
//! own loop (see `bridge`). The tool list is the one the program offers.

use std::collections::VecDeque;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use aster_ai::provider::Request;
use aster_ai::{
    AgentEvent, AgentOptions, AiError, ContentBlock, InvokerExecutor, Message, ModelInfo,
    ModelResponse, Preset, Provider, ProviderConfig, StopReason, TurnEnd, TurnStop, run_with_tools,
};
use aster_shell::i18n::Language;
use aster_shell::theme::ThemeMode;
use aster_tools::{Audit, AuditRecord, Reason};

use super::bridge::{Bridge, pump, window};
use super::pdf_tests::{all_pages, feed, pdf_shell};
use super::*;
use aster_shell::toolbar::Command;

/// A model that follows a script: each request gets the next answer. It
/// records the tool names it was offered and the tool results it was sent.
struct Script {
    config: ProviderConfig,
    steps: Mutex<VecDeque<Vec<ContentBlock>>>,
    offered: Mutex<Vec<Vec<String>>>,
    results: Mutex<Vec<(String, bool)>>,
}

impl Script {
    fn new(steps: Vec<Vec<ContentBlock>>) -> Self {
        Self {
            config: {
                // A model with room for every tool of the kinds in view.
                let mut config = ProviderConfig::from_preset("script", Preset::Custom);
                config.context = aster_ai::ContextBudget::Tokens(65_536);
                config
            },
            steps: Mutex::new(steps.into()),
            offered: Mutex::new(Vec::new()),
            results: Mutex::new(Vec::new()),
        }
    }
}

impl Provider for Script {
    fn config(&self) -> &ProviderConfig {
        &self.config
    }

    fn stream(
        &self,
        request: &Request<'_>,
        on_piece: &mut dyn FnMut(aster_ai::Piece<'_>),
        _: &AtomicBool,
    ) -> Result<ModelResponse, AiError> {
        self.offered
            .lock()
            .unwrap()
            .push(request.tools.iter().map(|tool| tool.name.clone()).collect());
        if let Some(last) = request.messages.last() {
            for block in &last.content {
                if let ContentBlock::ToolResult { text, is_error, .. } = block {
                    self.results.lock().unwrap().push((text.clone(), *is_error));
                }
            }
        }
        let content = self
            .steps
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| vec![ContentBlock::text("the script ran out")]);
        for block in &content {
            if let ContentBlock::Text { text } = block {
                on_piece(aster_ai::Piece::Text(text));
            }
        }
        let stop = if content
            .iter()
            .any(|block| matches!(block, ContentBlock::ToolUse { .. }))
        {
            StopReason::ToolUse
        } else {
            StopReason::EndTurn
        };
        Ok(ModelResponse {
            content,
            stop,
            usage: None,
        })
    }

    fn list_models(&self, _: &AtomicBool) -> Result<Vec<ModelInfo>, AiError> {
        Ok(Vec::new())
    }
}

pub(super) fn call_of(name: &str, input: Value) -> Vec<ContentBlock> {
    vec![ContentBlock::ToolUse {
        id: "call-1".into(),
        name: name.into(),
        input,
        raw_input: None,
    }]
}

pub(super) fn says(text: &str) -> Vec<ContentBlock> {
    vec![ContentBlock::text(text)]
}

/// The user's answer to every question; the questions are kept.
pub(super) struct Answers {
    answer: Approval,
    asked: Mutex<Vec<(&'static str, Reason)>>,
    requests: Mutex<Vec<ApprovalRequest>>,
}

impl Approver for Answers {
    fn ask(&self, request: ApprovalRequest, _: Duration) -> Approval {
        self.asked
            .lock()
            .unwrap()
            .push((request.tool.name, request.reason));
        self.requests.lock().unwrap().push(request);
        self.answer
    }
}

pub(super) struct Outcome {
    pub(super) end: Result<TurnEnd, AiError>,
    pub(super) text: String,
    pub(super) asked: Vec<(&'static str, Reason)>,
    /// What the model was sent back for its tool calls: text, is_error.
    pub(super) results: Vec<(String, bool)>,
    /// The tool names offered with each request.
    pub(super) offered: Vec<Vec<String>>,
    pub(super) audit: Vec<AuditRecord>,
    /// The questions as the approver was shown them.
    pub(super) requests: Vec<ApprovalRequest>,
}

/// One user turn. `levels` are the documents the user has opened to the
/// assistant, `background` runs alongside (it is what the PDF worker would
/// send).
pub(super) fn turn(
    shell: &mut Shell,
    levels: &[(TabId, Level)],
    steps: Vec<Vec<ContentBlock>>,
    answer: Approval,
    background: Option<Vec<aster_pdf::Event>>,
    pdf: Option<TabId>,
) -> Outcome {
    let ui = window();
    let (bridge, jobs) = Bridge::new();
    let bridge = Arc::new(bridge);
    let mut policy = Policy::default();
    for (id, level) in levels {
        policy.grant(&id.0.to_string(), Some(*level));
    }
    let policy = Arc::new(Mutex::new(policy));
    let approver = Arc::new(Answers {
        answer,
        asked: Mutex::new(Vec::new()),
        requests: Mutex::new(Vec::new()),
    });
    let audit = Arc::new(Audit::in_memory());
    let invoker = Invoker::new(
        policy.clone(),
        Arc::new(ShellHost { ui: bridge.clone() }),
        approver.clone(),
        audit.clone(),
    );
    let model = Script::new(steps);
    let mut text = String::new();
    let end = pump(&ui, shell, &jobs, || {
        std::thread::scope(|scope| {
            if let (Some(events), Some(id)) = (background, pdf) {
                let bridge = &bridge;
                scope.spawn(move || feed(bridge, id, events));
            }
            let tools = || offered_tools(&*bridge, &policy, "chat-1");
            let executor =
                InvokerExecutor::new(&invoker, model.config(), "chat-1", TurnStop::new());
            let mut conversation = vec![Message::user(vec![ContentBlock::text("please do it")])];
            let mut sink = |event: AgentEvent| {
                if let AgentEvent::TextDelta(delta) = event {
                    text.push_str(&delta);
                }
            };
            run_with_tools(
                &model,
                &mut conversation,
                &tools,
                &executor,
                &AgentOptions::default(),
                &mut sink,
                &AtomicBool::new(false),
            )
        })
    });
    let asked = approver.asked.lock().unwrap().clone();
    let results = model.results.lock().unwrap().clone();
    let offered = model.offered.lock().unwrap().clone();
    Outcome {
        end,
        text,
        asked,
        results,
        offered,
        audit: audit.recent(),
        requests: approver.requests.lock().unwrap().clone(),
    }
}

pub(super) fn read(ui: &AppWindow, shell: &mut Shell, id: TabId, tool: &str, args: Value) -> Value {
    let mut args = args;
    args["document"] = json!(id.0.to_string());
    let text = run_on_document(ui, shell, id, tool, &args, None).expect("a read");
    serde_json::from_str(&text).unwrap_or(Value::String(text))
}

pub(super) fn undo(shell: &mut Shell) {
    assert!(
        shell.run(Command::Undo),
        "one undo step takes the edit back"
    );
}

// --- Markdown ---------------------------------------------------------------

#[test]
fn markdown_a_line_is_replaced_after_the_user_says_yes_and_one_undo_takes_it_back() {
    let ui = window();
    let mut shell = Shell::new(ThemeMode::Light, Language::En);
    let id = shell.open_untitled(DocKind::Markdown);
    shell
        .markdown(id)
        .unwrap()
        .apply_external(0..0, "teh cat\n", Selection::caret(0))
        .unwrap();
    after_tab_change(&ui, &mut shell);
    let doc = id.0.to_string();
    let outcome = turn(
        &mut shell,
        &[(id, Level::Ask)],
        vec![
            call_of(
                "replace_lines",
                json!({ "document": doc, "start_line": 1, "end_line": 1, "text": "the cat" }),
            ),
            says("Fixed the typo."),
        ],
        Approval::Allow,
        None,
        None,
    );
    assert_eq!(outcome.end.unwrap(), TurnEnd::Finished);
    assert_eq!(outcome.text, "Fixed the typo.");
    assert_eq!(outcome.asked, [("replace_lines", Reason::Edit)]);
    assert_eq!(outcome.results.len(), 1);
    assert!(!outcome.results[0].1, "{:?}", outcome.results);
    assert_eq!(
        shell.markdown(id).unwrap().document.text().to_string(),
        "the cat\n"
    );
    // The first request offered the Markdown tools, not the Word ones.
    assert!(outcome.offered[0].contains(&"replace_lines".to_owned()));
    assert!(!outcome.offered[0].contains(&"read_word".to_owned()));
    // Audited as asked and allowed.
    let record = outcome
        .audit
        .iter()
        .find(|r| r.tool == "replace_lines")
        .unwrap();
    assert_eq!(
        (record.verdict, record.approval, record.ok),
        ("ask", Some("allow"), true)
    );
    undo(&mut shell);
    assert_eq!(
        shell.markdown(id).unwrap().document.text().to_string(),
        "teh cat\n"
    );
}

#[test]
fn markdown_a_no_is_final_and_changes_nothing() {
    let ui = window();
    let mut shell = Shell::new(ThemeMode::Light, Language::En);
    let id = shell.open_untitled(DocKind::Markdown);
    shell
        .markdown(id)
        .unwrap()
        .apply_external(0..0, "teh cat\n", Selection::caret(0))
        .unwrap();
    after_tab_change(&ui, &mut shell);
    let outcome = turn(
        &mut shell,
        &[(id, Level::Ask)],
        vec![
            call_of(
                "replace_lines",
                json!({ "document": id.0.to_string(), "start_line": 1, "end_line": 1, "text": "x" }),
            ),
            says("Understood, I left it."),
        ],
        Approval::Deny,
        None,
        None,
    );
    assert_eq!(outcome.end.unwrap(), TurnEnd::Finished);
    assert_eq!(outcome.asked.len(), 1);
    assert!(outcome.results[0].1, "a denial comes back as an error");
    assert_eq!(
        shell.markdown(id).unwrap().document.text().to_string(),
        "teh cat\n"
    );
    let record = outcome
        .audit
        .iter()
        .find(|r| r.tool == "replace_lines")
        .unwrap();
    assert_eq!(record.approval, Some("deny"));
}

// --- Workbook -----------------------------------------------------------------

#[test]
fn workbook_cells_are_written_after_the_user_says_yes_and_one_undo_takes_them_back() {
    let ui = window();
    let mut shell = Shell::new(ThemeMode::Light, Language::En);
    let id = shell.open_untitled(DocKind::Sheets);
    after_tab_change(&ui, &mut shell);
    let before = read(&ui, &mut shell, id, "read_sheet", json!({}));
    let sheet = before["sheet"]
        .as_str()
        .expect("the sheet's name")
        .to_owned();
    let outcome = turn(
        &mut shell,
        &[(id, Level::Ask)],
        vec![
            call_of(
                "write_cells",
                json!({
                    "document": id.0.to_string(),
                    "sheet": sheet,
                    "start": "A1",
                    "rows": [["Total", "42"]]
                }),
            ),
            says("Wrote the total."),
        ],
        Approval::Allow,
        None,
        None,
    );
    assert_eq!(outcome.end.unwrap(), TurnEnd::Finished);
    assert_eq!(outcome.text, "Wrote the total.");
    assert_eq!(outcome.asked, [("write_cells", Reason::Edit)]);
    assert!(!outcome.results[0].1, "{:?}", outcome.results);
    assert!(outcome.offered[0].contains(&"read_sheet".to_owned()));
    assert!(!outcome.offered[0].contains(&"replace_lines".to_owned()));
    let after = read(&ui, &mut shell, id, "read_sheet", json!({})).to_string();
    assert!(after.contains("Total") && after.contains("42"), "{after}");
    undo(&mut shell);
    let undone = read(&ui, &mut shell, id, "read_sheet", json!({})).to_string();
    assert!(!undone.contains("Total"), "{undone}");
}

// --- Word ----------------------------------------------------------------------

fn word_text(shell: &mut Shell, id: TabId) -> String {
    match shell.contents.get_mut(&id) {
        Some(Content::Doc(tab)) => tab.view.document().plain_text(),
        _ => panic!("a Word tab"),
    }
}

#[test]
fn word_text_is_inserted_after_the_user_says_yes_and_one_undo_takes_it_back() {
    let ui = window();
    let mut shell = Shell::new(ThemeMode::Light, Language::En);
    let id = shell.open_untitled(DocKind::Writer);
    after_tab_change(&ui, &mut shell);
    assert_eq!(word_text(&mut shell, id).trim(), "");
    let outcome = turn(
        &mut shell,
        &[(id, Level::Ask)],
        vec![
            call_of(
                "insert_text",
                json!({ "document": id.0.to_string(), "text": "Hello from the model", "position": "end" }),
            ),
            says("Added a greeting."),
        ],
        Approval::Allow,
        None,
        None,
    );
    assert_eq!(outcome.end.unwrap(), TurnEnd::Finished);
    assert_eq!(outcome.text, "Added a greeting.");
    assert_eq!(outcome.asked, [("insert_text", Reason::Edit)]);
    assert!(!outcome.results[0].1, "{:?}", outcome.results);
    assert!(outcome.offered[0].contains(&"read_word".to_owned()));
    assert!(!outcome.offered[0].contains(&"read_sheet".to_owned()));
    assert!(word_text(&mut shell, id).contains("Hello from the model"));
    let read_back = read(&ui, &mut shell, id, "read_word", json!({})).to_string();
    assert!(read_back.contains("Hello from the model"), "{read_back}");
    undo(&mut shell);
    assert!(!word_text(&mut shell, id).contains("Hello"));
}

// --- Presentation ---------------------------------------------------------------

#[test]
fn presentation_a_slide_is_added_after_the_user_says_yes_and_one_undo_takes_it_back() {
    let ui = window();
    let mut shell = Shell::new(ThemeMode::Light, Language::En);
    let id = shell.open_untitled(DocKind::Slides);
    after_tab_change(&ui, &mut shell);
    let count = |shell: &mut Shell| match shell.contents.get_mut(&id) {
        Some(Content::Slides(tab)) => tab.view.count(),
        _ => panic!("a presentation tab"),
    };
    let before = count(&mut shell);
    let outcome = turn(
        &mut shell,
        &[(id, Level::Ask)],
        vec![
            call_of(
                "add_slide",
                json!({ "document": id.0.to_string(), "title": "Agenda", "body": ["One", "Two"] }),
            ),
            says("Added the agenda slide."),
        ],
        Approval::Allow,
        None,
        None,
    );
    assert_eq!(outcome.end.unwrap(), TurnEnd::Finished);
    assert_eq!(outcome.text, "Added the agenda slide.");
    assert_eq!(outcome.asked, [("add_slide", Reason::Edit)]);
    assert!(!outcome.results[0].1, "{:?}", outcome.results);
    assert!(outcome.offered[0].contains(&"read_slides".to_owned()));
    assert!(!outcome.offered[0].contains(&"read_word".to_owned()));
    assert_eq!(count(&mut shell), before + 1);
    let read_back = read(&ui, &mut shell, id, "read_slides", json!({})).to_string();
    assert!(read_back.contains("Agenda"), "{read_back}");
    undo(&mut shell);
    assert_eq!(count(&mut shell), before);
}

// --- PDF ------------------------------------------------------------------------

#[test]
fn pdf_pages_are_read_without_a_question_and_the_text_goes_back_as_data() {
    let _ui = window();
    let (mut shell, id) = pdf_shell();
    let outcome = turn(
        &mut shell,
        &[(id, Level::Ask)],
        vec![
            call_of(
                "read_pdf",
                json!({ "document": id.0.to_string(), "from": 1, "to": 2 }),
            ),
            says("It is a lease."),
        ],
        Approval::Allow,
        Some(all_pages()),
        Some(id),
    );
    assert_eq!(outcome.end.unwrap(), TurnEnd::Finished);
    assert_eq!(outcome.text, "It is a lease.");
    // Reading needs no question at this level.
    assert!(outcome.asked.is_empty());
    assert_eq!(outcome.results.len(), 1);
    let (result, is_error) = &outcome.results[0];
    assert!(!is_error, "{result}");
    assert!(
        result.contains("LEASE AGREEMENT") && result.contains("Termination"),
        "{result}"
    );
    // Only the PDF tools were offered, and no tool that edits.
    let offered = &outcome.offered[0];
    assert!(offered.contains(&"read_pdf".to_owned()));
    assert!(
        !offered.contains(&"replace_lines".to_owned())
            && !offered.contains(&"read_word".to_owned())
    );
    let record = outcome.audit.iter().find(|r| r.tool == "read_pdf").unwrap();
    assert_eq!((record.verdict, record.ok), ("allow", true));
}

// --- The tool list grows with what the model opens -----------------------------

#[test]
fn creating_a_document_of_a_new_kind_grows_the_list_at_the_next_request() {
    let ui = window();
    let mut shell = Shell::new(ThemeMode::Light, Language::En);
    // Nothing is open to the assistant: only the file and app tools.
    let outcome = turn(
        &mut shell,
        &[],
        vec![
            call_of(
                "create_document",
                json!({ "kind": "word", "title": "Notes" }),
            ),
            says("Made it."),
        ],
        Approval::Allow,
        None,
        None,
    );
    assert_eq!(outcome.end.unwrap(), TurnEnd::Finished);
    assert_eq!(outcome.asked, [("create_document", Reason::Create)]);
    assert!(!outcome.results[0].1, "{:?}", outcome.results);
    assert_eq!(outcome.offered.len(), 2);
    assert!(!outcome.offered[0].contains(&"read_word".to_owned()));
    assert!(outcome.offered[1].contains(&"read_word".to_owned()));
    let listed = documents(&mut shell);
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].kind, "word");
    assert_eq!(listed[0].title, "Notes");
    let _ = ui;
}

// --- create_document, open_file and save_document ------------------------------

/// Run one host call on the interface thread of the test.
fn host_call(
    shell: &mut Shell,
    tool: &str,
    document: Option<&DocumentInfo>,
    args: Value,
) -> Result<String, String> {
    let ui = window();
    let (bridge, jobs) = Bridge::new();
    let host = ShellHost { ui: bridge };
    let tool = aster_tools::find(tool).expect("a tool");
    pump(&ui, shell, &jobs, || host.run(tool, document, &args))
}

#[test]
fn blank_documents_of_every_kind_can_be_made_and_a_bad_kind_is_refused() {
    let mut shell = Shell::new(ThemeMode::Light, Language::En);
    for (kind, listed, content) in [
        ("word", "word", "doc"),
        ("spreadsheet", "spreadsheet", "sheet"),
        ("presentation", "presentation", "slides"),
    ] {
        let made = host_call(&mut shell, "create_document", None, json!({ "kind": kind }))
            .unwrap_or_else(|e| panic!("{kind}: {e}"));
        let id: u32 = serde_json::from_str::<Value>(&made).unwrap()["document"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        let found = documents(&mut shell)
            .into_iter()
            .find(|d| d.id == id.to_string())
            .expect("listed");
        assert_eq!(found.kind, listed);
        let has = matches!(
            (content, shell.contents.get(&TabId(id))),
            ("doc", Some(Content::Doc(_)))
                | ("sheet", Some(Content::Sheet(_)))
                | ("slides", Some(Content::Slides(_)))
        );
        assert!(has, "{kind}: the tab has the right content");
    }
    // A title is given to the tab.
    host_call(
        &mut shell,
        "create_document",
        None,
        json!({ "kind": "word", "title": "Minutes" }),
    )
    .unwrap();
    assert!(documents(&mut shell).iter().any(|d| d.title == "Minutes"));
    // Markdown still needs its text; a PDF cannot be made.
    assert!(
        host_call(&mut shell, "create_document", None, json!({}))
            .unwrap_err()
            .contains("text")
    );
    let error = host_call(
        &mut shell,
        "create_document",
        None,
        json!({ "kind": "pdf" }),
    )
    .unwrap_err();
    assert!(
        error.contains("word, spreadsheet or presentation"),
        "{error}"
    );
}

#[test]
fn open_file_takes_the_kinds_the_app_opens_and_refuses_the_rest() {
    for yes in [
        "a.md",
        "a.MARKDOWN",
        "a.txt",
        "a.docx",
        "a.DOCM",
        "a.xlsx",
        "a.xlsm",
        "a.pptx",
        "a.pptm",
        "a.pdf",
        "a.PDF",
    ] {
        assert!(openable(Path::new(yes)), "{yes}");
    }
    for no in ["a.exe", "a.doc", "a", "a.png", "a.zip", ".docx.bak"] {
        assert!(!openable(Path::new(no)), "{no}");
    }
    // A file that is not there, or a folder, is refused whatever its name.
    let mut shell = Shell::new(ThemeMode::Light, Language::En);
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing.docx");
    let error = host_call(
        &mut shell,
        "open_file",
        None,
        json!({ "path": missing.display().to_string() }),
    )
    .unwrap_err();
    assert!(error.contains("PDF"), "{error}");
    let other = dir.path().join("picture.png");
    std::fs::write(&other, b"x").unwrap();
    assert!(
        host_call(
            &mut shell,
            "open_file",
            None,
            json!({ "path": other.display().to_string() })
        )
        .is_err()
    );
}

#[test]
fn a_word_document_is_saved_only_to_its_own_file_and_only_as_the_user_was_shown() {
    let mut shell = Shell::new(ThemeMode::Light, Language::En);
    let id = shell.open_untitled(DocKind::Writer);
    let document = documents(&mut shell).into_iter().next().unwrap();
    // Never saved: nothing to save to, and the model is told what to do.
    let error = host_call(&mut shell, "save_document", Some(&document), json!({})).unwrap_err();
    assert!(error.contains("never saved"), "{error}");
    // With a file, the approval is for that file: another one is a change.
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("a.docx");
    let second = dir.path().join("b.docx");
    let set = |shell: &mut Shell, path: &Path| match shell.contents.get_mut(&id) {
        Some(Content::Doc(tab)) => tab.path = Some(path.to_owned()),
        _ => panic!("a Word tab"),
    };
    set(&mut shell, &first);
    let shown = fingerprint_of(&mut shell, id, "save_document", &Value::Null).unwrap();
    set(&mut shell, &second);
    assert_ne!(
        fingerprint_of(&mut shell, id, "save_document", &Value::Null),
        Some(shown.clone())
    );
    set(&mut shell, &first);
    assert_eq!(
        fingerprint_of(&mut shell, id, "save_document", &Value::Null),
        Some(shown.clone())
    );
    // An edit in between voids it too.
    let ui = window();
    let args = json!({ "document": id.0.to_string(), "text": "x", "position": "end" });
    run_on_document(&ui, &mut shell, id, "insert_text", &args, None).unwrap();
    let (bridge, jobs) = Bridge::new();
    let host = ShellHost { ui: bridge };
    let tool = aster_tools::find("save_document").unwrap();
    let stale = pump(&ui, &mut shell, &jobs, || {
        host.run_checked(tool, Some(&document), &Value::Null, Some(&shown))
    });
    assert_eq!(stale, Err(aster_tools::CHANGED_WHILE_ASKING.to_owned()));
    // The catalogue offers the tool for Word.
    assert!(
        aster_tools::find("save_document")
            .unwrap()
            .serves(aster_tools::Kind::Word)
    );
}

// --- A small context gets fewer tools --------------------------------------------

/// What `offered` gives for the next request of a model with `budget`
/// tokens of context, `reserve` of them for the reply.
fn offer_for(
    shell: &mut Shell,
    policy: &Arc<Mutex<Policy>>,
    budget: u64,
    reserve: u64,
) -> aster_ai::ToolOffer {
    let ui = window();
    let (bridge, jobs) = Bridge::new();
    let bridge = Arc::new(bridge);
    pump(&ui, shell, &jobs, || {
        offered(&*bridge, policy, "chat-1", budget, reserve)
    })
}

#[test]
fn a_local_servers_default_context_gets_the_core_tools_of_the_tab_in_front() {
    let mut shell = Shell::new(ThemeMode::Light, Language::En);
    let mut ids = Vec::new();
    for kind in ["word", "spreadsheet", "presentation"] {
        host_call(&mut shell, "create_document", None, json!({ "kind": kind })).expect("created");
    }
    let mut policy = Policy::default();
    for document in documents(&mut shell) {
        policy.grant(&document.id, Some(Level::Trusted));
        ids.push((document.kind.clone(), TabId(document.id.parse().unwrap())));
    }
    assert_eq!(ids.len(), 3);
    let policy = Arc::new(Mutex::new(policy));
    // What the settings give a server on this computer left at Auto.
    let local = ProviderConfig::from_preset("local", Preset::Custom);
    let (budget, reserve) = (u64::from(local.context_tokens()), local.reply_reserve());
    assert_eq!((budget, reserve), (8_192, 2_048));
    let limit = aster_ai::offer::fixed_limit(budget, reserve);
    assert_eq!(limit, 4_096);
    let names = |offer: &aster_ai::ToolOffer| -> Vec<String> {
        offer.tools.iter().map(|tool| tool.name.clone()).collect()
    };
    for (kind, id) in &ids {
        shell.tabs.activate(*id);
        let offer = offer_for(&mut shell, &policy, budget, reserve);
        let tools = names(&offer);
        assert!(
            offer.fixed_tokens() <= limit,
            "{kind}: {}",
            offer.fixed_tokens()
        );
        // Only the front kind's tools, and the ones for every kind.
        let (own, other, extended) = match kind.as_str() {
            "word" => ("read_word", "read_slides", "format_text"),
            "spreadsheet" => ("read_sheet", "read_word", "format_text"),
            _ => ("read_slides", "read_word", "add_shape"),
        };
        assert!(tools.contains(&own.to_owned()), "{kind}");
        assert!(!tools.contains(&other.to_owned()), "{kind}");
        assert!(tools.contains(&"list_documents".to_owned()));
        assert!(!tools.contains(&extended.to_owned()), "{kind}");
        assert!(offer.note.is_some(), "{kind}");
    }
    // The same documents with a large context: everything for the three
    // kinds in view, no note.
    let big = offer_for(&mut shell, &policy, 131_072, 16_384);
    assert_eq!(big.note, None);
    let all = aster_ai::tool_defs(aster_tools::tools_for(&[
        aster_tools::Kind::Presentation,
        aster_tools::Kind::Spreadsheet,
        aster_tools::Kind::Word,
    ]));
    assert_eq!(big.tools, all);
}
