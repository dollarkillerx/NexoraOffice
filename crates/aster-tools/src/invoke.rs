//! The call pipeline both callers share: look up, check, find the target,
//! judge, ask, run, cut down, audit.
//!
//! A call can be cancelled while it runs (an MCP client sends
//! `notifications/cancelled`, or goes away): see [`CallToken`]. Up to the
//! moment the tool runs, a cancelled call stops and is refused; a question
//! waiting for the user is withdrawn through [`Approver::withdraw`]. Once
//! the tool runs it is not stopped.
//!
//! **One change at a time on a document.** A call that changes an open
//! document (an edit or a save, whether or not it needs a card) takes that
//! document's gate before it takes its fingerprint, and keeps it until its
//! change is made or refused. A second changing call on the same document
//! waits for the gate: its card is shown only after the first was answered
//! and its change made, against the document as it is then. Without this,
//! two cards of one reply were shown at once against the same version, and
//! the first change voided the second approval. The wait is not part of the
//! approval timeout (that starts when the card is shown), and a cancelled
//! call stops waiting at once without showing a card. Calls on different
//! documents, reads, and calls without a document do not wait. Lock order:
//! a call holds at most one gate; the gate table's mutex is only held
//! briefly (never while asking or running), and the token's `asking` lock is
//! taken only after the gate is held and never together with the table's.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};

use crate::audit::{Audit, AuditRecord, now_ms, summarise};
use crate::catalogue::{Capability, ToolSpec, find};
use crate::policy::{Level, Policy, Reason, Verdict, judge};
use crate::schema;

/// How long an approval waits for the user before it counts as refused.
pub const APPROVAL_TIMEOUT: Duration = Duration::from_secs(120);
/// Results longer than this many characters are cut.
pub const MAX_RESULT_CHARS: usize = 60_000;

/// An open document, as the application describes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentInfo {
    /// Stable while the document is open.
    pub id: String,
    pub title: String,
    pub path: Option<PathBuf>,
    /// `markdown`, `spreadsheet`, `presentation`, …
    pub kind: String,
    pub modified: bool,
}

/// Who is calling: `mcp:<client>` or `ai:<provider>/<model>`, and the
/// connection or conversation, which "allow for this session" is kept for.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Origin {
    pub caller: String,
    pub session: String,
}

impl Origin {
    pub fn new(caller: impl Into<String>, session: impl Into<String>) -> Self {
        Self {
            caller: caller.into(),
            session: session.into(),
        }
    }

    /// Whether the call comes from an external MCP client.
    pub fn is_mcp(&self) -> bool {
        self.caller.starts_with("mcp:")
    }
}

/// The application side: what is open, and running a tool once every check
/// has passed. Called from the caller's thread.
pub trait Host: Send + Sync {
    fn documents(&self) -> Vec<DocumentInfo>;
    /// Run `tool`. `document` is the document named by the `document`
    /// argument; `path` arguments have been made absolute and canonical. The
    /// result is text for the caller; an `Err` is a tool error the caller
    /// sees, not a failure of the call. A created or opened document is
    /// reported with a `document` field in the JSON text.
    fn run(
        &self,
        tool: &ToolSpec,
        document: Option<&DocumentInfo>,
        args: &Value,
    ) -> Result<String, String>;

    /// What the call would act on, as it is now: something that changes
    /// whenever what the user is shown on an approval card would be out of
    /// date (the document's text, the selection a tool replaces). Taken
    /// before the user is asked. An empty string for calls with nothing to
    /// compare (the default). `None` when the application could not tell,
    /// for instance because it did not answer in time: a call on a document
    /// is then refused rather than run unchecked.
    fn fingerprint(
        &self,
        tool: &ToolSpec,
        document: Option<&DocumentInfo>,
        args: &Value,
    ) -> Option<String> {
        let _ = (tool, document, args);
        Some(String::new())
    }

    /// Run a call the user approved, only if what it acts on is still what
    /// it was when they were asked (`expect`, from [`Self::fingerprint`]).
    /// The comparison and the change should happen in one step on the
    /// application's side, so nothing can slip in between; this default
    /// compares and then runs.
    fn run_checked(
        &self,
        tool: &ToolSpec,
        document: Option<&DocumentInfo>,
        args: &Value,
        expect: Option<&str>,
    ) -> Result<String, String> {
        if let Some(expect) = expect
            && self.fingerprint(tool, document, args).as_deref() != Some(expect)
        {
            return Err(CHANGED_WHILE_ASKING.to_owned());
        }
        self.run(tool, document, args)
    }
}

/// What a call gets when the document changed while the user was deciding.
pub const CHANGED_WHILE_ASKING: &str = "the document changed while the user was deciding, so the approved change was not made; read it again and retry";

/// What a cancelled call's audit record says went wrong. The caller does
/// not hear it: a cancelled MCP request gets no response at all.
pub const CANCELLED_BY_CLIENT: &str = "cancelled by the client";
/// The same for the built-in assistant.
pub const CANCELLED_BY_CALLER: &str = "cancelled by the caller";

/// The cancel switch of one call, shared by whoever started it (which keeps
/// a clone) and the invoker. Cancel it with [`Invoker::cancel`].
#[derive(Clone, Debug, Default)]
pub struct CallToken(Arc<TokenState>);

#[derive(Debug, Default)]
struct TokenState {
    cancelled: AtomicBool,
    /// The approval request the call is waiting on, if any. Its lock also
    /// orders cancelling against starting to ask.
    asking: Mutex<Option<u64>>,
}

impl CallToken {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the call has been cancelled.
    pub fn is_cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::SeqCst)
    }

    fn asking(&self) -> std::sync::MutexGuard<'_, Option<u64>> {
        self.0.asking.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A question for the user about one call.
#[derive(Clone, Debug)]
pub struct ApprovalRequest {
    /// Distinct for every request.
    pub id: u64,
    pub origin: Origin,
    pub tool: &'static ToolSpec,
    pub document: Option<DocumentInfo>,
    pub reason: Reason,
    pub args: Value,
    /// The call's token. It is cancelled before [`Approver::withdraw`] is
    /// called, so an approver that looks at it where it shows the question
    /// (on the interface thread) never shows a question already withdrawn.
    pub token: CallToken,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Approval {
    Allow,
    /// Allow, and the same tool on the same document for the rest of this
    /// conversation or connection.
    AllowSession,
    Deny,
    TimedOut,
}

impl Approval {
    fn key(self) -> &'static str {
        match self {
            Approval::Allow => "allow",
            Approval::AllowSession => "allow_session",
            Approval::Deny => "deny",
            Approval::TimedOut => "timed_out",
        }
    }
}

/// Asks the user. Blocks the calling thread until an answer or `timeout`.
pub trait Approver: Send + Sync {
    fn ask(&self, request: ApprovalRequest, timeout: Duration) -> Approval;

    /// The caller has given up on the call behind request `id` (an MCP
    /// client cancelled it, or was disconnected). Take the question down
    /// and let the `ask` waiting for it return now; whatever it returns,
    /// the call is refused as cancelled. Called from the cancelling thread,
    /// so it should hand the work over and return.
    ///
    /// It can come while `ask` has not shown the question yet (then
    /// `request.token` is already cancelled: do not show it), or just after
    /// the user answered (then there is nothing to do). An approver that
    /// does nothing here leaves the question up until the user answers or
    /// it times out; the call is refused as cancelled either way.
    fn withdraw(&self, id: u64) {
        let _ = id;
    }
}

/// What the caller gets back. A failed call is a result too (`is_error`),
/// so the model can read why and try something else.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolResult {
    pub text: String,
    pub is_error: bool,
}

impl ToolResult {
    fn ok(text: String) -> Self {
        Self {
            text: cut(text),
            is_error: false,
        }
    }

    fn error(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            is_error: true,
        }
    }
}

/// An error a caller can see; also how a [`ToolResult`] error reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolError(pub String);

fn cut(text: String) -> String {
    let count = text.chars().count();
    if count <= MAX_RESULT_CHARS {
        return text;
    }
    let end = text
        .char_indices()
        .nth(MAX_RESULT_CHARS)
        .map_or(text.len(), |(at, _)| at);
    format!(
        "{}\n[cut: {} more characters; ask for less, for example with start_line and max_lines]",
        &text[..end],
        count - MAX_RESULT_CHARS
    )
}

pub struct Invoker {
    policy: Arc<Mutex<Policy>>,
    host: Arc<dyn Host>,
    approver: Arc<dyn Approver>,
    audit: Arc<Audit>,
    /// "Allow for this session": session, tool, document id.
    allowed: Mutex<HashSet<(String, &'static str, String)>>,
    next_request: AtomicU64,
    timeout: Duration,
    /// Documents with a changing call in progress (see the module doc).
    gates: Mutex<HashSet<String>>,
    gate_freed: Condvar,
}

/// The gate of one document, held by a changing call. Released on drop.
struct GateGuard<'a> {
    invoker: &'a Invoker,
    key: String,
}

impl Drop for GateGuard<'_> {
    fn drop(&mut self) {
        let mut gates = self.invoker.gates();
        gates.remove(&self.key);
        drop(gates);
        self.invoker.gate_freed.notify_all();
    }
}

/// What a call targets once its arguments are understood.
enum Target {
    None,
    Document(DocumentInfo),
    Path(PathBuf),
}

impl Invoker {
    pub fn new(
        policy: Arc<Mutex<Policy>>,
        host: Arc<dyn Host>,
        approver: Arc<dyn Approver>,
        audit: Arc<Audit>,
    ) -> Self {
        Self {
            policy,
            host,
            approver,
            audit,
            allowed: Mutex::new(HashSet::new()),
            next_request: AtomicU64::new(1),
            timeout: APPROVAL_TIMEOUT,
            gates: Mutex::new(HashSet::new()),
            gate_freed: Condvar::new(),
        }
    }

    fn gates(&self) -> std::sync::MutexGuard<'_, HashSet<String>> {
        self.gates.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Wait for the gate of `key`; `None` when `token` is cancelled first.
    fn take_gate(&self, key: &str, token: &CallToken) -> Option<GateGuard<'_>> {
        let mut gates = self.gates();
        loop {
            if token.is_cancelled() {
                return None;
            }
            if gates.insert(key.to_owned()) {
                return Some(GateGuard {
                    invoker: self,
                    key: key.to_owned(),
                });
            }
            // `cancel` wakes this up; the timeout is only a safety net.
            gates = self
                .gate_freed
                .wait_timeout(gates, Duration::from_millis(200))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// Wait this long for approvals instead of two minutes; for tests.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn policy(&self) -> &Arc<Mutex<Policy>> {
        &self.policy
    }

    pub fn audit(&self) -> &Arc<Audit> {
        &self.audit
    }

    /// Forget the "allow for this session" answers of a conversation or
    /// connection that has ended.
    pub fn end_session(&self, session: &str) {
        if let Ok(mut allowed) = self.allowed.lock() {
            allowed.retain(|(s, _, _)| s != session);
        }
    }

    fn policy_now(&self) -> Policy {
        self.policy.lock().map(|p| p.clone()).unwrap_or_default()
    }

    /// Make a tool call. Exactly one audit record is written.
    pub fn call(&self, origin: &Origin, name: &str, args: &Value) -> ToolResult {
        self.call_with(origin, name, args, &CallToken::new())
    }

    /// [`Self::call`], which another thread can cancel through `token`
    /// (see [`Self::cancel`]). A cancelled call comes back as an error
    /// result, and its audit record says it was cancelled.
    pub fn call_with(
        &self,
        origin: &Origin,
        name: &str,
        args: &Value,
        token: &CallToken,
    ) -> ToolResult {
        let mut record = AuditRecord {
            time: now_ms(),
            caller: origin.caller.clone(),
            tool: name.to_owned(),
            document: None,
            verdict: "invalid",
            approval: None,
            ok: false,
            error: None,
            arguments: summarise(args),
        };
        let result = self.call_inner(origin, name, args, token, &mut record);
        record.ok = !result.is_error;
        // The pipeline's own messages are fixed text; a tool's may repeat
        // what the user looked for, so it is not copied (see `call_inner`).
        if result.is_error && record.error.is_none() {
            record.error = Some(result.text.chars().take(300).collect());
        }
        self.audit.record(record);
        result
    }

    /// Cancel the call running with `token`: it stops before its tool runs,
    /// and a question it is waiting on is withdrawn. A call already running
    /// its tool finishes. Cancelling twice, or a call that has ended, does
    /// nothing more.
    pub fn cancel(&self, token: &CallToken) {
        let (already, asking) = {
            let asking = token.asking();
            (token.0.cancelled.swap(true, Ordering::SeqCst), *asking)
        };
        if let (false, Some(id)) = (already, asking) {
            self.approver.withdraw(id);
        }
        // Wake a call waiting for a document's gate so it sees the cancel.
        drop(self.gates());
        self.gate_freed.notify_all();
    }

    fn call_inner(
        &self,
        origin: &Origin,
        name: &str,
        args: &Value,
        token: &CallToken,
        record: &mut AuditRecord,
    ) -> ToolResult {
        // Cancellation is looked at once the verdict is known (so that the
        // audit record has it): before asking, after asking, before running.
        let Some(tool) = find(name) else {
            return ToolResult::error(format!("unknown tool `{name}`"));
        };
        if let Err(problem) = schema::check(&tool.schema(), args) {
            return ToolResult::error(format!("invalid arguments: {problem}"));
        }
        let policy = self.policy_now();

        if tool.name == "list_documents" {
            record.verdict = "allow";
            return ToolResult::ok(self.list_documents(&policy, &origin.session));
        }

        // The target and its level.
        let (target, level) = if tool.on_document {
            let id = args["document"].as_str().unwrap_or_default();
            let found = self.host.documents().into_iter().find(|d| d.id == id);
            let Some(document) = found else {
                record.verdict = "hidden";
                return ToolResult::error(unknown_document(id));
            };
            let level = policy.level_for(&origin.session, &document.id, document.path.as_deref());
            record.document = Some(document.title.clone());
            (Target::Document(document), level)
        } else if let Some(path) = args.get("path").and_then(Value::as_str) {
            let path = match canonical(path) {
                Ok(path) => path,
                Err(error) => {
                    record.verdict = "hidden";
                    return ToolResult::error(error);
                }
            };
            let level = policy.level_of_path(&path);
            (Target::Path(path), level)
        } else {
            // Creating a document follows the level of new documents.
            (Target::None, policy.create_level())
        };

        let mut verdict = judge(level, tool.capability);
        // What the call acts on, as the user will be shown it.
        let mut expect: Option<String> = None;
        if verdict == Verdict::Hidden {
            record.verdict = "hidden";
            return ToolResult::error(match &target {
                Target::Document(document) => unknown_document(&document.id),
                Target::Path(path) => {
                    format!("no folder or file `{}` that you may see", path.display())
                }
                Target::None => "not allowed".to_owned(),
            });
        }
        let document = match &target {
            Target::Document(document) => Some(document.clone()),
            _ => None,
        };
        let document_key = document.as_ref().map(|d| d.id.clone()).unwrap_or_default();
        // One change at a time on a document. Taken before the verdict is
        // finished (a "allow for this session" answered meanwhile counts)
        // and before the fingerprint.
        let _gate = if document.is_some()
            && matches!(tool.capability, Capability::Edit | Capability::Save)
            && matches!(verdict, Verdict::Allow | Verdict::Ask(_))
        {
            match self.take_gate(&document_key, token) {
                Some(gate) => Some(gate),
                None => {
                    record.verdict = if matches!(verdict, Verdict::Ask(_)) {
                        "ask"
                    } else {
                        "allow"
                    };
                    return cancelled(origin, record);
                }
            }
        } else {
            None
        };
        if let Verdict::Ask(_) = verdict
            && self.allowed.lock().is_ok_and(|allowed| {
                allowed.contains(&(origin.session.clone(), tool.name, document_key.clone()))
            })
        {
            verdict = Verdict::Allow;
        }
        match verdict {
            Verdict::Allow => record.verdict = "allow",
            Verdict::Deny(reason) => {
                record.verdict = "deny";
                return ToolResult::error(refusal(reason));
            }
            Verdict::Hidden => unreachable!(),
            Verdict::Ask(reason) => {
                record.verdict = "ask";
                expect = self.host.fingerprint(tool, document.as_ref(), args);
                if expect.is_none() && tool.on_document {
                    // What the user would be shown cannot be checked later:
                    // asking would let an approval run on a document that
                    // has changed since.
                    return ToolResult::error(UNCHECKABLE);
                }
                let id = self.next_request.fetch_add(1, Ordering::Relaxed);
                {
                    // Under the token's lock: a cancel either comes before
                    // this, or finds the id to withdraw.
                    let mut asking = token.asking();
                    if token.is_cancelled() {
                        return cancelled(origin, record);
                    }
                    *asking = Some(id);
                }
                let request = ApprovalRequest {
                    id,
                    origin: origin.clone(),
                    tool,
                    document: document.clone(),
                    reason,
                    args: args.clone(),
                    token: token.clone(),
                };
                let answer = self.approver.ask(request, self.timeout);
                *token.asking() = None;
                // Whatever the answer, a call cancelled meanwhile is not
                // made: nobody is waiting for its result.
                if token.is_cancelled() {
                    record.approval = Some("cancelled");
                    return cancelled(origin, record);
                }
                record.approval = Some(answer.key());
                match answer {
                    Approval::Allow => {}
                    Approval::AllowSession => {
                        if let Ok(mut allowed) = self.allowed.lock() {
                            allowed.insert((origin.session.clone(), tool.name, document_key));
                        }
                    }
                    Approval::Deny => {
                        return ToolResult::error(DECLINED);
                    }
                    Approval::TimedOut => {
                        return ToolResult::error(NOT_ANSWERED);
                    }
                }
            }
        }

        if token.is_cancelled() {
            return cancelled(origin, record);
        }
        let mut args = args.clone();
        if let Target::Path(path) = &target {
            args["path"] = Value::String(path.display().to_string());
        }
        let ran = match expect.as_deref() {
            Some(expect) => self
                .host
                .run_checked(tool, document.as_ref(), &args, Some(expect)),
            None => self.host.run(tool, document.as_ref(), &args),
        };
        match ran {
            Ok(text) => {
                // A document the caller made itself it may go on editing;
                // only that caller, and only until the document is saved.
                if tool.capability == Capability::Create
                    && let Ok(value) = serde_json::from_str::<Value>(&text)
                    && let Some(id) = value["document"].as_str()
                    && let Ok(mut policy) = self.policy.lock()
                {
                    policy.grant_creator(&origin.session, id, Level::Trusted);
                }
                ToolResult::ok(text)
            }
            Err(error) => {
                record.error = Some(
                    if error == CHANGED_WHILE_ASKING {
                        "the document changed while the user was deciding; the approved change was not made"
                    } else {
                        "the tool reported an error"
                    }
                    .to_owned(),
                );
                ToolResult::error(error)
            }
        }
    }

    fn list_documents(&self, policy: &Policy, session: &str) -> String {
        let documents: Vec<Value> = self
            .host
            .documents()
            .into_iter()
            .filter_map(|document| {
                let level = policy.level_for(session, &document.id, document.path.as_deref());
                (level != Level::Off).then(|| {
                    json!({
                        "id": document.id,
                        "title": document.title,
                        "path": document.path.as_ref().map(|p| p.display().to_string()),
                        "kind": document.kind,
                        "modified": document.modified,
                        "access": level.key(),
                    })
                })
            })
            .collect();
        json!({ "documents": documents }).to_string()
    }
}

/// Said when the application cannot tell what a document holds, so an
/// approval could not be checked against it.
pub const UNCHECKABLE: &str = "Aster Office could not tell what the document holds now, so the action was not taken; try again";

/// The error for a document that is not open, or that the caller may not
/// see: the two read the same, so a hidden document does not exist.
pub fn unknown_document(id: &str) -> String {
    format!("no open document `{id}` that you may see; call list_documents")
}

fn cancelled(origin: &Origin, record: &mut AuditRecord) -> ToolResult {
    let text = if origin.is_mcp() {
        CANCELLED_BY_CLIENT
    } else {
        CANCELLED_BY_CALLER
    };
    record.error = Some(text.to_owned());
    ToolResult::error(text)
}

/// What a call returns when the person answers an approval card with "no".
pub const DECLINED: &str = "the user declined this action";

/// What a call returns when the person does not answer in time. It asks
/// the caller not to try again by itself: a real MCP client (Claude Code)
/// tried the same edit twice more after a timeout, each time making the
/// person wait for another card nobody was watching.
pub const NOT_ANSWERED: &str = "the user did not answer in time; the action was not taken. \
Do not try it again on your own: tell the user, and ask before trying again";

const READ_ONLY_REFUSAL: &str = "you have read-only access to this; changes are not allowed";
const NOT_ALLOWED_PREFIX: &str = "not allowed: ";

fn refusal(reason: Reason) -> String {
    match reason {
        Reason::ReadOnly => READ_ONLY_REFUSAL.to_owned(),
        other => format!("{NOT_ALLOWED_PREFIX}{}", other.key()),
    }
}

/// Whether an error result is a refusal (the policy level said no, or the
/// person did not allow it) rather than a failure. The interface shows the
/// first as "declined"; the model reads the same text either way. A
/// document that changed while the person was asked
/// ([`CHANGED_WHILE_ASKING`]) is a failure of an approved edit, not a
/// refusal.
pub fn is_refusal(text: &str) -> bool {
    text == DECLINED
        || text == NOT_ANSWERED
        || text == READ_ONLY_REFUSAL
        || text.starts_with(NOT_ALLOWED_PREFIX)
}

/// An absolute path with `..` and links resolved, so that a folder rule
/// cannot be stepped out of.
fn canonical(path: &str) -> Result<PathBuf, String> {
    let path = Path::new(path);
    if !path.is_absolute() {
        return Err(format!("`{}` is not an absolute path", path.display()));
    }
    path.canonicalize()
        .map_err(|_| format!("no folder or file `{}` that you may see", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_timeout_asks_the_caller_not_to_try_again_by_itself() {
        assert!(
            NOT_ANSWERED.starts_with("the user did not answer in time; the action was not taken. ")
        );
        assert!(NOT_ANSWERED.contains("ask before trying again"));
        assert!(!NOT_ANSWERED.contains('\n'));
    }

    struct FakeHost {
        documents: Vec<DocumentInfo>,
        runs: Mutex<Vec<(String, Value)>>,
        /// The documents' text version; tests change it while asking.
        version: Mutex<u64>,
        /// The application does not answer when asked for a fingerprint.
        silent: Mutex<bool>,
    }

    impl Host for FakeHost {
        fn documents(&self) -> Vec<DocumentInfo> {
            self.documents.clone()
        }

        fn fingerprint(
            &self,
            tool: &ToolSpec,
            _: Option<&DocumentInfo>,
            _: &Value,
        ) -> Option<String> {
            if *self.silent.lock().unwrap() {
                return None;
            }
            Some(if tool.on_document {
                format!("v{}", self.version.lock().unwrap())
            } else {
                String::new()
            })
        }

        fn run(
            &self,
            tool: &ToolSpec,
            _: Option<&DocumentInfo>,
            args: &Value,
        ) -> Result<String, String> {
            self.runs
                .lock()
                .unwrap()
                .push((tool.name.to_owned(), args.clone()));
            if matches!(tool.name, "insert_text" | "replace_lines") {
                *self.version.lock().unwrap() += 1;
            }
            match tool.name {
                "create_document" => Ok(json!({"document": "9"}).to_string()),
                "read_document" => Ok("1: 你好".to_owned()),
                "save_document" => Err("the disk is full".to_owned()),
                _ => Ok("done".to_owned()),
            }
        }
    }

    struct FakeApprover {
        answer: Approval,
        asked: Mutex<Vec<ApprovalRequest>>,
    }

    impl Approver for FakeApprover {
        fn ask(&self, request: ApprovalRequest, _: Duration) -> Approval {
            self.asked.lock().unwrap().push(request);
            self.answer
        }
    }

    fn setup(answer: Approval) -> (Invoker, Arc<FakeHost>, Arc<FakeApprover>) {
        let host = Arc::new(FakeHost {
            documents: vec![
                DocumentInfo {
                    id: "1".into(),
                    title: "笔记.md".into(),
                    path: Some("/notes/笔记.md".into()),
                    kind: "markdown".into(),
                    modified: false,
                },
                DocumentInfo {
                    id: "2".into(),
                    title: "私密.md".into(),
                    path: Some("/private/私密.md".into()),
                    kind: "markdown".into(),
                    modified: true,
                },
            ],
            runs: Mutex::new(Vec::new()),
            version: Mutex::new(1),
            silent: Mutex::new(false),
        });
        let approver = Arc::new(FakeApprover {
            answer,
            asked: Mutex::new(Vec::new()),
        });
        let mut policy = Policy::default();
        policy.set_folder("/notes".into(), Level::Ask);
        let invoker = Invoker::new(
            Arc::new(Mutex::new(policy)),
            host.clone(),
            approver.clone(),
            Arc::new(Audit::in_memory()),
        );
        (invoker, host, approver)
    }

    fn ai() -> Origin {
        Origin::new("ai:test/model", "conversation-1")
    }

    #[test]
    fn documents_without_access_do_not_exist() {
        let (invoker, host, _) = setup(Approval::Allow);
        let listed = invoker.call(&ai(), "list_documents", &json!({}));
        assert!(!listed.is_error);
        assert!(listed.text.contains("笔记.md"));
        assert!(!listed.text.contains("私密"));
        assert!(listed.text.contains("\"access\":\"ask\""));
        let hidden = invoker.call(&ai(), "read_document", &json!({"document": "2"}));
        assert!(hidden.is_error);
        assert!(hidden.text.contains("no open document `2`"));
        // The same answer as for a document that is not open at all.
        let missing = invoker.call(&ai(), "read_document", &json!({"document": "5"}));
        assert!(missing.text.contains("no open document `5`"));
        assert!(host.runs.lock().unwrap().is_empty());
        let records = invoker.audit().recent();
        assert_eq!(records.len(), 3);
        assert_eq!(records[1].verdict, "hidden");
    }

    #[test]
    fn reading_runs_and_changes_are_asked_about() {
        let (invoker, host, approver) = setup(Approval::Allow);
        let read = invoker.call(&ai(), "read_document", &json!({"document": "1"}));
        assert_eq!(read.text, "1: 你好");
        assert!(approver.asked.lock().unwrap().is_empty());
        let insert = invoker.call(
            &ai(),
            "insert_text",
            &json!({"document": "1", "text": "新"}),
        );
        assert!(!insert.is_error);
        let asked = approver.asked.lock().unwrap();
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].reason, Reason::Edit);
        assert_eq!(asked[0].document.as_ref().unwrap().title, "笔记.md");
        assert_eq!(host.runs.lock().unwrap().len(), 2);
        let records = invoker.audit().recent();
        assert_eq!(records[1].approval, Some("allow"));
        assert_eq!(records[1].arguments["text"]["chars"], 1);
    }

    #[test]
    fn a_refusal_or_no_answer_stops_the_call() {
        for answer in [Approval::Deny, Approval::TimedOut] {
            let (invoker, host, _) = setup(answer);
            let result = invoker.call(
                &ai(),
                "replace_selection",
                &json!({"document": "1", "text": "x"}),
            );
            assert!(result.is_error);
            assert!(is_refusal(&result.text), "{}", result.text);
            assert!(host.runs.lock().unwrap().is_empty());
        }
    }

    #[test]
    fn only_refusals_read_as_refusals() {
        assert!(is_refusal(&refusal(Reason::ReadOnly)));
        assert!(is_refusal(&refusal(Reason::Edit)));
        assert!(!is_refusal(CHANGED_WHILE_ASKING));
        assert!(!is_refusal(UNCHECKABLE));
        assert!(!is_refusal("the disk is full"));
    }

    #[test]
    fn allowing_for_the_session_stops_asking_in_that_session_only() {
        let (invoker, _, approver) = setup(Approval::AllowSession);
        let args = json!({"document": "1", "text": "x"});
        invoker.call(&ai(), "insert_text", &args);
        invoker.call(&ai(), "insert_text", &args);
        assert_eq!(approver.asked.lock().unwrap().len(), 1);
        // Another tool, another session: asked again.
        invoker.call(&ai(), "replace_selection", &args);
        invoker.call(
            &Origin::new("mcp:client", "connection-1"),
            "insert_text",
            &args,
        );
        assert_eq!(approver.asked.lock().unwrap().len(), 3);
        invoker.end_session("conversation-1");
        invoker.call(&ai(), "insert_text", &args);
        assert_eq!(approver.asked.lock().unwrap().len(), 4);
    }

    #[test]
    fn read_only_refuses_changes_and_trusted_asks_before_saving() {
        let (invoker, host, approver) = setup(Approval::Allow);
        invoker
            .policy()
            .lock()
            .unwrap()
            .set_folder("/notes".into(), Level::ReadOnly);
        let refused = invoker.call(&ai(), "insert_text", &json!({"document": "1", "text": "x"}));
        assert!(refused.is_error);
        assert!(refused.text.contains("read-only"));
        invoker
            .policy()
            .lock()
            .unwrap()
            .set_folder("/notes".into(), Level::Trusted);
        assert!(
            !invoker
                .call(&ai(), "insert_text", &json!({"document": "1", "text": "x"}))
                .is_error
        );
        assert!(approver.asked.lock().unwrap().is_empty());
        // Saving asks; the host's failure comes back as a tool error.
        let saved = invoker.call(&ai(), "save_document", &json!({"document": "1"}));
        assert_eq!(approver.asked.lock().unwrap()[0].reason, Reason::Save);
        assert_eq!(saved, ToolResult::error("the disk is full"));
        assert_eq!(host.runs.lock().unwrap().len(), 2);
    }

    #[test]
    fn bad_calls_are_errors_with_a_record() {
        let (invoker, _, _) = setup(Approval::Allow);
        assert!(
            invoker
                .call(&ai(), "rm_rf", &json!({}))
                .text
                .contains("unknown tool")
        );
        assert!(
            invoker
                .call(&ai(), "read_document", &json!({}))
                .text
                .contains("missing argument")
        );
        let records = invoker.audit().recent();
        assert_eq!(records.len(), 2);
        assert!(records.iter().all(|r| r.verdict == "invalid" && !r.ok));
    }

    #[test]
    fn creating_asks_and_the_new_document_is_granted() {
        let (invoker, _, approver) = setup(Approval::Allow);
        let created = invoker.call(&ai(), "create_document", &json!({"text": "# 新"}));
        assert!(!created.is_error);
        assert_eq!(approver.asked.lock().unwrap()[0].reason, Reason::Create);
        let policy = invoker.policy().lock().unwrap();
        assert_eq!(
            policy.level_for("conversation-1", "9", None),
            Level::Trusted
        );
        assert_eq!(policy.level_for("connection-2", "9", None), Level::Off);
    }

    #[test]
    fn paths_are_checked_after_resolving_them() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir(root.join("open")).unwrap();
        std::fs::create_dir(root.join("closed")).unwrap();
        let (invoker, host, _) = setup(Approval::Allow);
        invoker
            .policy()
            .lock()
            .unwrap()
            .set_folder(root.join("open"), Level::ReadOnly);
        let inside = root.join("open");
        let listed = invoker.call(
            &ai(),
            "list_folder",
            &json!({"path": inside.display().to_string()}),
        );
        assert!(!listed.is_error);
        // `..` does not get out of the folder.
        let escape = format!("{}/../closed", inside.display());
        let refused = invoker.call(&ai(), "list_folder", &json!({"path": escape}));
        assert!(refused.is_error);
        assert!(
            invoker
                .call(&ai(), "list_folder", &json!({"path": "relative"}))
                .is_error
        );
        assert_eq!(host.runs.lock().unwrap().len(), 1);
    }

    #[test]
    fn long_results_are_cut() {
        let long = "字".repeat(MAX_RESULT_CHARS + 10);
        let cut = cut(long);
        assert!(cut.ends_with("max_lines]"));
        assert!(cut.contains("10 more characters"));
    }

    #[test]
    fn a_tools_own_error_text_stays_out_of_the_audit_log() {
        // The tool's message can repeat what was searched for; the caller
        // gets it, the log does not.
        let (invoker, _, _) = setup(Approval::Allow);
        invoker
            .policy()
            .lock()
            .unwrap()
            .set_folder("/notes".into(), Level::FullAccess);
        let saved = invoker.call(&ai(), "save_document", &json!({"document": "1"}));
        assert_eq!(saved.text, "the disk is full");
        let record = invoker.audit().recent().pop().unwrap();
        assert_eq!(record.error.as_deref(), Some("the tool reported an error"));
        // Creating while new documents are read-only is refused, not asked.
        invoker.policy().lock().unwrap().untitled = Level::ReadOnly;
        let refused = invoker.call(
            &ai(),
            "create_document",
            &json!({"text": "x", "title": "秘密标题"}),
        );
        assert!(refused.is_error);
        let record = invoker.audit().recent().pop().unwrap();
        assert_eq!(record.verdict, "deny");
        assert_eq!(record.arguments["title"]["chars"], 4);
    }

    /// Approves, but first changes the document, as the user typing (or
    /// another call landing) while the card is open would.
    struct ChangingApprover {
        host: Arc<FakeHost>,
    }

    impl Approver for ChangingApprover {
        fn ask(&self, _: ApprovalRequest, _: Duration) -> Approval {
            *self.host.version.lock().unwrap() += 1;
            Approval::Allow
        }
    }

    /// Says when it is asked, then waits until the question is withdrawn
    /// and answers "allow" anyway: the invoker must not run the call.
    struct WithdrawnApprover {
        asked: Mutex<std::sync::mpsc::Sender<(u64, CallToken)>>,
        withdrawn_tx: Mutex<std::sync::mpsc::Sender<u64>>,
        withdrawn_rx: Mutex<std::sync::mpsc::Receiver<u64>>,
        withdrawn: Mutex<Vec<u64>>,
    }

    impl Approver for WithdrawnApprover {
        fn ask(&self, request: ApprovalRequest, timeout: Duration) -> Approval {
            let _ = self
                .asked
                .lock()
                .unwrap()
                .send((request.id, request.token.clone()));
            match self.withdrawn_rx.lock().unwrap().recv_timeout(timeout) {
                Ok(id) => {
                    assert_eq!(id, request.id);
                    assert!(request.token.is_cancelled());
                    Approval::Allow
                }
                Err(_) => Approval::TimedOut,
            }
        }

        fn withdraw(&self, id: u64) {
            self.withdrawn.lock().unwrap().push(id);
            let _ = self.withdrawn_tx.lock().unwrap().send(id);
        }
    }

    #[test]
    fn cancelling_withdraws_the_question_and_refuses_the_call() {
        let (_, host, _) = setup(Approval::Allow);
        let (asked_tx, asked) = std::sync::mpsc::channel();
        let (withdrawn_tx, withdrawn_rx) = std::sync::mpsc::channel();
        let approver = Arc::new(WithdrawnApprover {
            asked: Mutex::new(asked_tx),
            withdrawn_tx: Mutex::new(withdrawn_tx),
            withdrawn_rx: Mutex::new(withdrawn_rx),
            withdrawn: Mutex::new(Vec::new()),
        });
        let mut policy = Policy::default();
        policy.set_folder("/notes".into(), Level::Ask);
        let invoker = Arc::new(
            Invoker::new(
                Arc::new(Mutex::new(policy)),
                host.clone(),
                approver.clone(),
                Arc::new(Audit::in_memory()),
            )
            .with_timeout(Duration::from_secs(30)),
        );
        let token = CallToken::new();
        let calling = {
            let (invoker, token) = (invoker.clone(), token.clone());
            std::thread::spawn(move || {
                invoker.call_with(
                    &Origin::new("mcp:client", "connection-1"),
                    "insert_text",
                    &json!({"document": "1", "text": "x"}),
                    &token,
                )
            })
        };
        let (id, seen) = asked.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(!seen.is_cancelled());
        invoker.cancel(&token);
        // A second cancel does not withdraw again.
        invoker.cancel(&token);
        let result = calling.join().unwrap();
        assert_eq!(result, ToolResult::error(CANCELLED_BY_CLIENT));
        assert_eq!(*approver.withdrawn.lock().unwrap(), [id]);
        assert!(host.runs.lock().unwrap().is_empty());
        let record = invoker.audit().recent().pop().unwrap();
        assert_eq!(record.verdict, "ask");
        assert_eq!(record.approval, Some("cancelled"));
        assert_eq!(record.error.as_deref(), Some(CANCELLED_BY_CLIENT));
        assert!(!record.ok);
        // Cancelling a call that has ended does nothing.
        invoker.cancel(&token);
        assert_eq!(approver.withdrawn.lock().unwrap().len(), 1);
    }

    #[test]
    fn a_call_cancelled_before_it_starts_is_not_asked_about_or_run() {
        let (invoker, host, approver) = setup(Approval::Allow);
        let token = CallToken::new();
        invoker.cancel(&token);
        let changed = invoker.call_with(
            &ai(),
            "insert_text",
            &json!({"document": "1", "text": "x"}),
            &token,
        );
        assert_eq!(changed, ToolResult::error(CANCELLED_BY_CALLER));
        assert!(approver.asked.lock().unwrap().is_empty());
        // A read is not asked about; it is stopped before it runs.
        let read = invoker.call_with(&ai(), "read_document", &json!({"document": "1"}), &token);
        assert!(read.is_error);
        assert!(host.runs.lock().unwrap().is_empty());
        let records = invoker.audit().recent();
        assert_eq!(records[0].verdict, "ask");
        assert_eq!(records[0].approval, None);
        assert_eq!(records[1].verdict, "allow");
        assert_eq!(records[1].error.as_deref(), Some(CANCELLED_BY_CALLER));
        // A token nobody cancelled changes nothing.
        let read = invoker.call_with(
            &ai(),
            "read_document",
            &json!({"document": "1"}),
            &CallToken::new(),
        );
        assert_eq!(read.text, "1: 你好");
    }

    #[test]
    fn an_approved_change_is_not_made_on_a_document_that_changed_meanwhile() {
        let (_, host, _) = setup(Approval::Allow);
        let mut policy = Policy::default();
        policy.set_folder("/notes".into(), Level::Ask);
        let invoker = Invoker::new(
            Arc::new(Mutex::new(policy)),
            host.clone(),
            Arc::new(ChangingApprover { host: host.clone() }),
            Arc::new(Audit::in_memory()),
        );
        let args = json!({"document": "1", "start_line": 1, "end_line": 1, "text": ""});
        let result = invoker.call(&ai(), "replace_lines", &args);
        assert_eq!(result, ToolResult::error(CHANGED_WHILE_ASKING));
        assert!(host.runs.lock().unwrap().is_empty());
        let record = invoker.audit().recent().pop().unwrap();
        assert_eq!(
            record.error.as_deref(),
            Some(
                "the document changed while the user was deciding; the approved change was not made"
            )
        );
        // Unchanged while asking: it runs.
        let (invoker, host, _) = setup(Approval::Allow);
        assert!(!invoker.call(&ai(), "replace_lines", &args).is_error);
        assert_eq!(host.runs.lock().unwrap().len(), 1);
    }

    /// Hands every question to the test and waits for the test's answer.
    struct ScriptedApprover {
        asked: Mutex<std::sync::mpsc::Sender<ApprovalRequest>>,
        answers: Mutex<std::sync::mpsc::Receiver<Approval>>,
        timeouts: Mutex<Vec<Duration>>,
    }

    type Asked = std::sync::mpsc::Receiver<ApprovalRequest>;
    type Answers = std::sync::mpsc::Sender<Approval>;

    impl Approver for ScriptedApprover {
        fn ask(&self, request: ApprovalRequest, timeout: Duration) -> Approval {
            self.timeouts.lock().unwrap().push(timeout);
            let _ = self.asked.lock().unwrap().send(request);
            self.answers
                .lock()
                .unwrap()
                .recv_timeout(timeout)
                .unwrap_or(Approval::TimedOut)
        }
    }

    fn scripted(timeout: Duration) -> (Arc<Invoker>, Arc<FakeHost>, Asked, Answers) {
        let doc = |id: &str| DocumentInfo {
            id: id.into(),
            title: format!("{id}.md"),
            path: Some(format!("/notes/{id}.md").into()),
            kind: "markdown".into(),
            modified: false,
        };
        let host = Arc::new(FakeHost {
            documents: vec![doc("1"), doc("3")],
            runs: Mutex::new(Vec::new()),
            version: Mutex::new(1),
            silent: Mutex::new(false),
        });
        let (asked_tx, asked) = std::sync::mpsc::channel();
        let (answers_tx, answers) = std::sync::mpsc::channel();
        let approver = Arc::new(ScriptedApprover {
            asked: Mutex::new(asked_tx),
            answers: Mutex::new(answers),
            timeouts: Mutex::new(Vec::new()),
        });
        let mut policy = Policy::default();
        policy.set_folder("/notes".into(), Level::Ask);
        let invoker = Arc::new(
            Invoker::new(
                Arc::new(Mutex::new(policy)),
                host.clone(),
                approver,
                Arc::new(Audit::in_memory()),
            )
            .with_timeout(timeout),
        );
        (invoker, host, asked, answers_tx)
    }

    fn insert_on(
        invoker: &Arc<Invoker>,
        document: &str,
        token: &CallToken,
    ) -> std::thread::JoinHandle<ToolResult> {
        let (invoker, token, document) = (invoker.clone(), token.clone(), document.to_owned());
        std::thread::spawn(move || {
            invoker.call_with(
                &ai(),
                "insert_text",
                &json!({"document": document, "text": "x"}),
                &token,
            )
        })
    }

    const SECOND: Duration = Duration::from_secs(5);
    const BRIEF: Duration = Duration::from_millis(300);

    #[test]
    fn changes_to_one_document_are_asked_about_and_made_one_at_a_time() {
        let (invoker, host, asked, answers) = scripted(Duration::from_secs(30));
        let first = insert_on(&invoker, "1", &CallToken::new());
        asked.recv_timeout(SECOND).unwrap();
        let second = insert_on(&invoker, "1", &CallToken::new());
        // The second card does not appear while the first is open.
        assert!(asked.recv_timeout(BRIEF).is_err());
        answers.send(Approval::Allow).unwrap();
        // Now it does, against the document as the first change left it.
        asked.recv_timeout(SECOND).unwrap();
        assert_eq!(host.runs.lock().unwrap().len(), 1);
        assert_eq!(*host.version.lock().unwrap(), 2);
        answers.send(Approval::Allow).unwrap();
        assert!(!first.join().unwrap().is_error);
        let second = second.join().unwrap();
        assert!(!second.is_error, "{}", second.text);
        assert_eq!(host.runs.lock().unwrap().len(), 2);
    }

    #[test]
    fn a_refused_first_card_lets_the_second_be_asked() {
        let (invoker, host, asked, answers) = scripted(Duration::from_secs(30));
        let first = insert_on(&invoker, "1", &CallToken::new());
        asked.recv_timeout(SECOND).unwrap();
        let second = insert_on(&invoker, "1", &CallToken::new());
        answers.send(Approval::Deny).unwrap();
        asked.recv_timeout(SECOND).unwrap();
        answers.send(Approval::Allow).unwrap();
        assert_eq!(first.join().unwrap(), ToolResult::error(DECLINED));
        assert!(!second.join().unwrap().is_error);
        assert_eq!(host.runs.lock().unwrap().len(), 1);
    }

    #[test]
    fn changes_to_different_documents_are_asked_about_together() {
        let (invoker, _, asked, answers) = scripted(Duration::from_secs(30));
        let first = insert_on(&invoker, "1", &CallToken::new());
        let second = insert_on(&invoker, "3", &CallToken::new());
        asked.recv_timeout(SECOND).unwrap();
        asked.recv_timeout(SECOND).unwrap();
        answers.send(Approval::Allow).unwrap();
        answers.send(Approval::Allow).unwrap();
        // (The fake host has one version for all documents, so one of the
        // two approvals may be stale here; only the two cards matter.)
        let _ = (first.join().unwrap(), second.join().unwrap());
    }

    #[test]
    fn a_call_cancelled_while_waiting_stops_at_once_and_never_asks() {
        let (invoker, host, asked, answers) = scripted(Duration::from_secs(30));
        let first = insert_on(&invoker, "1", &CallToken::new());
        asked.recv_timeout(SECOND).unwrap();
        let token = CallToken::new();
        let second = insert_on(&invoker, "1", &token);
        assert!(asked.recv_timeout(BRIEF).is_err());
        let started = std::time::Instant::now();
        invoker.cancel(&token);
        assert_eq!(
            second.join().unwrap(),
            ToolResult::error(CANCELLED_BY_CALLER)
        );
        assert!(started.elapsed() < Duration::from_secs(2));
        assert!(asked.try_recv().is_err());
        let record = invoker.audit().recent().pop().unwrap();
        assert_eq!(record.verdict, "ask");
        assert_eq!(record.approval, None);
        // The first call is not disturbed, and the gate is free again.
        answers.send(Approval::Allow).unwrap();
        assert!(!first.join().unwrap().is_error);
        let third = insert_on(&invoker, "1", &CallToken::new());
        asked.recv_timeout(SECOND).unwrap();
        answers.send(Approval::Allow).unwrap();
        assert!(!third.join().unwrap().is_error);
        assert_eq!(host.runs.lock().unwrap().len(), 2);
    }

    #[test]
    fn waiting_for_the_gate_does_not_use_up_the_approval_time() {
        let (invoker, host, asked, answers) = scripted(Duration::from_millis(900));
        let first = insert_on(&invoker, "1", &CallToken::new());
        asked.recv_timeout(SECOND).unwrap();
        let second = insert_on(&invoker, "1", &CallToken::new());
        std::thread::sleep(Duration::from_millis(600));
        answers.send(Approval::Allow).unwrap();
        asked.recv_timeout(SECOND).unwrap();
        // Counted from the first call's start, the second card would be
        // out of time by now; it has its whole time from being shown.
        std::thread::sleep(Duration::from_millis(600));
        answers.send(Approval::Allow).unwrap();
        assert!(!first.join().unwrap().is_error);
        let second = second.join().unwrap();
        assert!(!second.is_error, "{}", second.text);
        assert_eq!(host.runs.lock().unwrap().len(), 2);
    }

    #[test]
    fn a_document_call_that_cannot_be_checked_is_not_asked_or_run() {
        let (invoker, host, approver) = setup(Approval::Allow);
        *host.silent.lock().unwrap() = true;
        let args = json!({"document": "1", "start_line": 1, "end_line": 1, "text": ""});
        let result = invoker.call(&ai(), "replace_lines", &args);
        assert_eq!(result, ToolResult::error(UNCHECKABLE));
        assert!(approver.asked.lock().unwrap().is_empty());
        assert!(host.runs.lock().unwrap().is_empty());
    }
}
