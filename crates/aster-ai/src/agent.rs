//! The agent loop: one user turn, which may take several model requests.
//! The model answers; when it stops to use tools, the calls are run (up to
//! [`MAX_PARALLEL_TOOL_CALLS`] at the same time; calls on one document run
//! one after another in the reply's order, calls on different documents
//! side by side), their results go back in one user message, and the model
//! is asked again, until it finishes, is cut off, declines, runs out of
//! steps, or the user stops it.
//!
//! The conversation is kept valid for the next request whatever happens:
//! every tool call gets a result, run or not. Calls in a reply that did not
//! end in a request for tools (cut off at the output limit, declined) are
//! never run; they get an error result saying so. Calls left without a
//! result by a stopped turn get one at the start of the next turn.
//!
//! Before every request the history is fitted to the provider's context
//! budget ([`crate::budget`]); a model that cannot use tools is asked
//! without them (the provider's capabilities say so, or the first request
//! shows it: [`AgentEvent::ToolsUnsupported`]) and answers in plain
//! question and answer. The tool list is asked for before every request,
//! so a caller can offer only the tools that fit what is open.
//!
//! A request that fails before anything was shown (rate limit, overload,
//! server error, a connection reset) is tried again up to three more times
//! ([`crate::RetryPolicy`]), each wait announced by [`AgentEvent::Retrying`]
//! and cut short by cancel; nothing is retried after the user saw output.
//! Every answered request reports [`AgentEvent::Usage`] when the server said.
//!
//! Tools run only through the caller's [`ToolExecutor`]. In the application
//! that is an [`InvokerExecutor`], which goes through the policy, the
//! approvals and the audit log of `aster-tools`.

use std::borrow::Cow;
use std::collections::HashSet;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;

use aster_tools::{CallToken, Invoker, Origin, ToolResult};
use serde_json::Value;

use crate::budget;
use crate::conversation::{ContentBlock, Message, Role};
use crate::error::AiError;
use crate::limits::MAX_PARALLEL_TOOL_CALLS;
use crate::offer::ToolOffer;
use crate::prompt::{NO_TOOLS_NOTE, SYSTEM_PROMPT};
use crate::provider::{
    ModelResponse, Piece, Provider, ProviderConfig, Request, StopReason, ToolDef, Usage,
};
use crate::redact::redact;
use crate::retry::{self, RetryPolicy};

/// How many model requests one user turn may take.
pub const DEFAULT_MAX_STEPS: usize = 25;

/// The result text for calls a stopped turn left without one.
pub const CANCELLED_RESULT: &str = "Not run: cancelled by the user.";

/// The most of an invalid tool input quoted back to the model.
const MAX_QUOTED_INPUT: usize = 2000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentOptions {
    /// Model requests per user turn; at least 1.
    pub max_steps: usize,
    /// Whether to mask likely secrets in the user's message and in tool
    /// results before they go to the provider.
    pub redact: bool,
    /// How a request that failed because the provider is busy is asked
    /// again.
    pub retry: RetryPolicy,
}

impl Default for AgentOptions {
    fn default() -> Self {
        Self {
            max_steps: DEFAULT_MAX_STEPS,
            redact: true,
            retry: RetryPolicy::default(),
        }
    }
}

/// Runs the model's tool calls. Called from several threads at once (up to
/// [`MAX_PARALLEL_TOOL_CALLS`]) when a reply has several calls on different
/// documents (calls on one document never overlap), and it may block (an
/// approval can take minutes).
pub trait ToolExecutor: Sync {
    fn execute(&self, name: &str, input: &Value) -> ToolResult;
}

impl<F> ToolExecutor for F
where
    F: Fn(&str, &Value) -> ToolResult + Sync,
{
    fn execute(&self, name: &str, input: &Value) -> ToolResult {
        self(name, input)
    }
}

/// Stops the tool calls of one turn: those waiting for the user's approval
/// have their question withdrawn, and those not started yet are refused as
/// cancelled when they come up. Cloned into the place that can stop the
/// turn; stopping it does not stop the model's request, which the turn's
/// own cancel flag does.
#[derive(Clone, Debug, Default)]
pub struct TurnStop(std::sync::Arc<std::sync::Mutex<StopState>>);

#[derive(Debug, Default)]
struct StopState {
    stopped: bool,
    next: u64,
    /// The calls running now, by a number of this turn's own.
    running: Vec<(u64, CallToken)>,
}

impl TurnStop {
    pub fn new() -> Self {
        Self::default()
    }

    fn state(&self) -> std::sync::MutexGuard<'_, StopState> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn is_stopped(&self) -> bool {
        self.state().stopped
    }

    /// Stop the turn's calls. Never waits for the user or for a call; safe
    /// on the interface thread.
    pub fn stop(&self, invoker: &Invoker) {
        let running = {
            let mut state = self.state();
            state.stopped = true;
            state
                .running
                .iter()
                .map(|(_, token)| token.clone())
                .collect::<Vec<_>>()
        };
        for token in running {
            invoker.cancel(&token);
        }
    }

    /// A token for a call about to run, cancelled already if the turn was
    /// stopped. Pair with [`Self::finished`].
    fn begin(&self, invoker: &Invoker) -> (u64, CallToken) {
        let token = CallToken::new();
        let (number, stopped) = {
            let mut state = self.state();
            state.next += 1;
            let number = state.next;
            state.running.push((number, token.clone()));
            (number, state.stopped)
        };
        if stopped {
            invoker.cancel(&token);
        }
        (number, token)
    }

    fn finished(&self, number: u64) {
        self.state().running.retain(|(n, _)| *n != number);
    }
}

/// The executor the application uses: every call goes through the
/// [`Invoker`], as `ai:<provider>/<model>` in the conversation's session,
/// and can be stopped with the turn's [`TurnStop`].
pub struct InvokerExecutor<'a> {
    invoker: &'a Invoker,
    origin: Origin,
    stop: TurnStop,
}

impl<'a> InvokerExecutor<'a> {
    pub fn new(
        invoker: &'a Invoker,
        provider: &ProviderConfig,
        conversation_id: &str,
        stop: TurnStop,
    ) -> Self {
        Self {
            invoker,
            origin: Origin::new(provider.caller(), conversation_id),
            stop,
        }
    }
}

impl ToolExecutor for InvokerExecutor<'_> {
    fn execute(&self, name: &str, input: &Value) -> ToolResult {
        // A stopped turn's call still goes through the invoker, already
        // cancelled: it is refused there and audited as cancelled.
        let (number, token) = self.stop.begin(self.invoker);
        let result = self.invoker.call_with(&self.origin, name, input, &token);
        self.stop.finished(number);
        result
    }
}

/// What a turn reports while it runs, in order. Every turn ends with
/// exactly one [`AgentEvent::Done`] or [`AgentEvent::Error`].
#[derive(Clone, Debug, PartialEq)]
pub enum AgentEvent {
    /// Secrets were masked in the user's message before it was sent.
    Redacted {
        count: usize,
    },
    /// More of the assistant's text.
    TextDelta(String),
    /// More of the model's thinking: shown apart from the answer, never
    /// part of it, never sent as an instruction.
    ThinkingDelta(String),
    /// The model cannot use tools (the server refused them): this turn,
    /// and the conversation after it, goes on without. Sent once, before
    /// the request is asked again.
    ToolsUnsupported,
    /// The history did not fit the context budget, so the copy that goes
    /// to the model is shorter than the conversation: `dropped` messages
    /// from the start are left out, `shortened` tool results are cut. Sent
    /// when it first happens in a turn, and again when more is left out.
    HistoryTrimmed {
        dropped: usize,
        shortened: usize,
    },
    /// A request failed in a way that is worth asking again (the provider
    /// is busy or failed, the connection was reset before any reply) and
    /// will be sent again after `wait_secs`. Nothing of the failed reply
    /// was shown. `attempt` counts the retries: 1 for the first. `kind` is
    /// the [`AiError::kind`] of the failure.
    Retrying {
        attempt: u32,
        wait_secs: u64,
        kind: &'static str,
    },
    /// What one model request used, as the provider counted it; sent once
    /// per request, after its reply, only when the provider said.
    Usage {
        input: u64,
        output: u64,
        cached: u64,
    },
    /// A tool call is part of the reply and will run (or be refused, for
    /// invalid input). Sent for every call of a reply up front, so a
    /// caller can show all of them at once; the call may still be waiting
    /// for an earlier call on the same document ([`AgentEvent::ToolCallRunning`]
    /// says when it begins).
    ToolCallStarted {
        id: String,
        name: String,
        input: Value,
    },
    /// A worker begins the call now. Sent once per call that is run, after
    /// its [`AgentEvent::ToolCallStarted`] and before its
    /// [`AgentEvent::ToolCallFinished`]; never for a call refused for invalid
    /// input or one no thread could be started for. Calls on one document
    /// get it in the reply's order, each only after the one before ended.
    ToolCallRunning {
        id: String,
    },
    /// A tool call ended. `result` is what the model gets, after masking;
    /// `redacted` counts what was masked.
    ToolCallFinished {
        id: String,
        name: String,
        result: ToolResult,
        redacted: usize,
    },
    /// One model request is complete (step 1, 2, …).
    StepFinished {
        step: usize,
        stop: StopReason,
    },
    Done {
        end: TurnEnd,
    },
    /// The turn failed, or was stopped ([`AiError::Cancelled`]).
    Error(AiError),
}

/// How a turn that did not fail ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TurnEnd {
    /// The model finished its answer.
    Finished,
    /// The answer was cut off at the output limit.
    MaxTokens,
    /// The model or the provider's safety filter declined.
    Refusal,
    /// The turn used all its steps while the model still wanted tools.
    StepLimit,
    /// Any other stop reason, by the provider's name for it.
    Other(String),
}

/// Run one user turn. The caller has already pushed the user's message
/// (see [`crate::user_message`]); the assistant's messages and the tool
/// results are appended to `conversation` as the turn goes.
///
/// Blocks until the turn ends; run it on a worker thread. `sink` gets the
/// [`AgentEvent`]s on this thread. Setting `cancel` stops the turn as soon
/// as the stream or the running tool calls allow: text streamed by an
/// unfinished reply is not kept in the conversation.
pub fn run(
    provider: &dyn Provider,
    conversation: &mut Vec<Message>,
    tools: &[ToolDef],
    executor: &dyn ToolExecutor,
    options: &AgentOptions,
    sink: &mut dyn FnMut(AgentEvent),
    cancel: &AtomicBool,
) -> Result<TurnEnd, AiError> {
    run_with_tools(
        provider,
        conversation,
        &|| tools.to_vec(),
        executor,
        options,
        sink,
        cancel,
    )
}

/// Like [`run`], with the tool list asked for again before every model
/// request: the caller can offer the tools that fit what is open now, and
/// a tool call that opens a document of a new kind makes the next step's
/// list grow. The list is counted into the context budget. `tools` is
/// called on this thread; it should return the same list for the same
/// state, in a stable order, so the provider's cache of the prompt and
/// tools holds between steps that did not change it.
pub fn run_with_tools(
    provider: &dyn Provider,
    conversation: &mut Vec<Message>,
    tools: &dyn Fn() -> Vec<ToolDef>,
    executor: &dyn ToolExecutor,
    options: &AgentOptions,
    sink: &mut dyn FnMut(AgentEvent),
    cancel: &AtomicBool,
) -> Result<TurnEnd, AiError> {
    run_with_offer(
        provider,
        conversation,
        &|| ToolOffer::all(tools()),
        executor,
        options,
        sink,
        cancel,
    )
}

/// Like [`run_with_tools`], with the list and a note for the system prompt
/// in one [`ToolOffer`] (see [`crate::offer`]): a caller that offers fewer
/// tools to a small context says so to the model in the note. The offer is
/// asked for before every model request, on this thread.
pub fn run_with_offer(
    provider: &dyn Provider,
    conversation: &mut Vec<Message>,
    offer: &dyn Fn() -> ToolOffer,
    executor: &dyn ToolExecutor,
    options: &AgentOptions,
    sink: &mut dyn FnMut(AgentEvent),
    cancel: &AtomicBool,
) -> Result<TurnEnd, AiError> {
    let result = turn(
        provider,
        conversation,
        offer,
        executor,
        options,
        sink,
        cancel,
    );
    match &result {
        Ok(end) => sink(AgentEvent::Done { end: end.clone() }),
        Err(error) => sink(AgentEvent::Error(error.clone())),
    }
    result
}

fn turn(
    provider: &dyn Provider,
    conversation: &mut Vec<Message>,
    offer: &dyn Fn() -> ToolOffer,
    executor: &dyn ToolExecutor,
    options: &AgentOptions,
    sink: &mut dyn FnMut(AgentEvent),
    cancel: &AtomicBool,
) -> Result<TurnEnd, AiError> {
    answer_dangling_calls(conversation);
    if conversation
        .last()
        .is_none_or(|last| last.role != Role::User)
    {
        return Err(AiError::NotConfigured(
            "the conversation must end with the user's message".into(),
        ));
    }
    if options.redact {
        let count = redact_message(conversation.last_mut().expect("checked above"));
        if count > 0 {
            sink(AgentEvent::Redacted { count });
        }
    }
    let max_steps = options.max_steps.max(1);
    let config = provider.config();
    let mut no_tools = !config.capabilities.tools;
    let mut trimmed = (0, 0);
    for step in 1..=max_steps {
        if cancel.load(Ordering::Relaxed) {
            return Err(AiError::Cancelled);
        }
        let mut response = None;
        // A second go, without tools, for a server that refuses them.
        for _attempt in 0..2 {
            let (all_tools, note) = if no_tools {
                (Vec::new(), None)
            } else {
                let offered = offer();
                (offered.tools, offered.note)
            };
            let system: Cow<'_, str> = if no_tools {
                Cow::Owned(format!("{SYSTEM_PROMPT}\n\n{NO_TOOLS_NOTE}"))
            } else if let Some(note) = note {
                Cow::Owned(format!("{SYSTEM_PROMPT}\n\n{note}"))
            } else {
                Cow::Borrowed(SYSTEM_PROMPT)
            };
            let cap = config.output_cap();
            let budget = u64::from(config.context_tokens());
            let reserve = config.reply_reserve();
            let fitted = budget::fit(&system, &all_tools, conversation, budget, reserve)?;
            if (fitted.dropped, fitted.shortened) != (0, 0)
                && (fitted.dropped > trimmed.0 || fitted.shortened > trimmed.1)
            {
                trimmed = (
                    fitted.dropped.max(trimmed.0),
                    fitted.shortened.max(trimmed.1),
                );
                sink(AgentEvent::HistoryTrimmed {
                    dropped: fitted.dropped,
                    shortened: fitted.shortened,
                });
            }
            let request = Request {
                system: &system,
                tools: &all_tools,
                messages: &fitted.messages,
                max_output_tokens: cap,
            };
            let outcome = stream_with_retry(provider, &request, &options.retry, sink, cancel);
            match outcome {
                Err(error)
                    if !no_tools && !all_tools.is_empty() && error.is_tools_unsupported() =>
                {
                    no_tools = true;
                    sink(AgentEvent::ToolsUnsupported);
                }
                other => {
                    response = Some(other);
                    break;
                }
            }
        }
        let Some(response) = response else {
            return Err(AiError::NotConfigured(
                "the model refused the request twice".into(),
            ));
        };
        let mut response = response?;
        if let Some(Usage {
            input,
            output,
            cached,
        }) = response.usage
        {
            sink(AgentEvent::Usage {
                input,
                output,
                cached,
            });
        }
        if no_tools {
            // A model that was not offered tools has no call to be run.
            response
                .content
                .retain(|block| !matches!(block, ContentBlock::ToolUse { .. }));
            if response.stop == StopReason::ToolUse {
                response.stop = StopReason::EndTurn;
            }
        }
        let calls: Vec<Call> = response
            .content
            .iter()
            .filter_map(|block| match block {
                ContentBlock::ToolUse {
                    id,
                    name,
                    input,
                    raw_input,
                } => Some(Call {
                    id: id.clone(),
                    name: name.clone(),
                    input: input.clone(),
                    raw_input: raw_input.clone(),
                }),
                _ => None,
            })
            .collect();
        if !response.content.is_empty() {
            conversation.push(Message::assistant(response.content));
        }
        sink(AgentEvent::StepFinished {
            step,
            stop: response.stop.clone(),
        });
        if response.stop != StopReason::ToolUse || calls.is_empty() {
            if !calls.is_empty() {
                let why = match &response.stop {
                    StopReason::MaxTokens => "Not run: the reply was cut off at the output limit before the call was complete.".to_string(),
                    other => format!("Not run: the reply ended ({}) instead of asking for the call.", stop_name(other)),
                };
                let results = calls
                    .iter()
                    .map(|call| ContentBlock::ToolResult {
                        tool_use_id: call.id.clone(),
                        text: why.clone(),
                        is_error: true,
                    })
                    .collect();
                conversation.push(Message::user(results));
            }
            return Ok(match response.stop {
                StopReason::EndTurn | StopReason::ToolUse => TurnEnd::Finished,
                StopReason::MaxTokens => TurnEnd::MaxTokens,
                StopReason::Refusal => TurnEnd::Refusal,
                StopReason::Other(reason) => TurnEnd::Other(reason),
            });
        }
        let results = execute(&calls, executor, options.redact, sink);
        conversation.push(Message::user(results));
        if cancel.load(Ordering::Relaxed) {
            return Err(AiError::Cancelled);
        }
    }
    Ok(TurnEnd::StepLimit)
}

/// One model request, sent again after a wait when it failed before any of
/// the reply was shown and the failure is one that passes (see
/// [`AiError::is_auto_retryable`]). Tools run only after a whole reply, so
/// a failed attempt leaves nothing behind. A [`AgentEvent::Retrying`] goes
/// out before each wait; the wait ends at once when `cancel` is set.
fn stream_with_retry(
    provider: &dyn Provider,
    request: &Request<'_>,
    policy: &RetryPolicy,
    sink: &mut dyn FnMut(AgentEvent),
    cancel: &AtomicBool,
) -> Result<ModelResponse, AiError> {
    let mut retries = 0;
    loop {
        let mut shown = false;
        let outcome = provider.stream(
            request,
            &mut |piece| {
                shown = true;
                match piece {
                    Piece::Text(text) => sink(AgentEvent::TextDelta(text.to_string())),
                    Piece::Thinking(text) => sink(AgentEvent::ThinkingDelta(text.to_string())),
                }
            },
            cancel,
        );
        let error = match outcome {
            Err(error)
                if !shown
                    && retries < policy.max_retries
                    && error.is_auto_retryable()
                    && !cancel.load(Ordering::Relaxed) =>
            {
                error
            }
            other => return other,
        };
        retries += 1;
        let wait = policy.wait_for(&error, retries, retry::jitter());
        sink(AgentEvent::Retrying {
            attempt: retries,
            wait_secs: wait.as_secs_f64().ceil().max(1.0) as u64,
            kind: error.kind(),
        });
        retry::sleep(wait, cancel)?;
    }
}

fn stop_name(stop: &StopReason) -> &str {
    match stop {
        StopReason::EndTurn => "end of turn",
        StopReason::ToolUse => "tool use",
        StopReason::MaxTokens => "output limit",
        StopReason::Refusal => "declined",
        StopReason::Other(reason) => reason,
    }
}

struct Call {
    id: String,
    name: String,
    input: Value,
    raw_input: Option<String>,
}

/// The result for a call no thread could be started for.
pub const NO_THREAD_RESULT: &str = "Not run: the tool call could not be started.";

/// Run the calls, up to [`MAX_PARALLEL_TOOL_CALLS`] at a time, and return
/// their results in the calls' order. Events are sent from this thread as
/// each call finishes.
fn execute(
    calls: &[Call],
    executor: &dyn ToolExecutor,
    redaction: bool,
    sink: &mut dyn FnMut(AgentEvent),
) -> Vec<ContentBlock> {
    execute_with(
        calls,
        executor,
        redaction,
        sink,
        MAX_PARALLEL_TOOL_CALLS,
        &|_| true,
    )
}

/// [`execute`] with the number of threads and, for the tests, a way to make
/// starting a thread fail: `may_spawn(n)` false makes the n-th fail as if
/// the system had refused it.
fn execute_with(
    calls: &[Call],
    executor: &dyn ToolExecutor,
    redaction: bool,
    sink: &mut dyn FnMut(AgentEvent),
    max_threads: usize,
    may_spawn: &dyn Fn(usize) -> bool,
) -> Vec<ContentBlock> {
    let mut results: Vec<Option<ToolResult>> = vec![None; calls.len()];
    let mut finished = |index: usize, mut result: ToolResult, sink: &mut dyn FnMut(AgentEvent)| {
        let mut redacted = 0;
        if redaction {
            let masked = redact(&result.text);
            result.text = masked.text;
            redacted = masked.count;
        }
        sink(AgentEvent::ToolCallFinished {
            id: calls[index].id.clone(),
            name: calls[index].name.clone(),
            result: result.clone(),
            redacted,
        });
        results[index] = Some(result);
    };
    for call in calls {
        sink(AgentEvent::ToolCallStarted {
            id: call.id.clone(),
            name: call.name.clone(),
            input: call.input.clone(),
        });
    }
    let mut valid = Vec::new();
    for (index, call) in calls.iter().enumerate() {
        match &call.raw_input {
            Some(raw) => finished(index, invalid_input(raw), sink),
            None => valid.push(index),
        }
    }
    // The calls that name one document run one after another, in the
    // reply's order: each is a chain, and a chain is one unit of work for
    // one worker. Reads wait in the chain too, which costs nothing: the
    // turn waits for every call of the reply anyway. Chains on different
    // documents run side by side. A few worker threads take the chains from
    // a shared queue, so a reply never starts more than `max_threads`
    // threads, and a call that blocks on an approval holds up only its own
    // chain's worker.
    let chains = chains(calls, &valid);
    let next = AtomicUsize::new(0);
    let chains = &chains;
    let next = &next;
    thread::scope(|scope| {
        let (tx, rx) = mpsc::channel();
        let workers = max_threads.max(1).min(chains.len());
        let mut started = 0;
        for worker in 0..workers {
            let tx = tx.clone();
            let work = move || {
                loop {
                    let Some(chain) = chains.get(next.fetch_add(1, Ordering::SeqCst)) else {
                        return;
                    };
                    for &index in chain {
                        let call = &calls[index];
                        if tx.send(Progress::Running(index)).is_err() {
                            return;
                        }
                        // A panic gives this call an error result; the
                        // rest of the chain still runs.
                        let result = catch_unwind(AssertUnwindSafe(|| {
                            executor.execute(&call.name, &call.input)
                        }))
                        .unwrap_or_else(|_| ToolResult {
                            text: "The tool failed unexpectedly.".into(),
                            is_error: true,
                        });
                        if tx.send(Progress::Done(index, result)).is_err() {
                            return;
                        }
                    }
                }
            };
            let spawned = if may_spawn(worker) {
                thread::Builder::new()
                    .name("aster-ai-tool".into())
                    .spawn_scoped(scope, work)
                    .map(drop)
            } else {
                // The closure, and its sender with it, is dropped here, as
                // a failed spawn drops it.
                drop(work);
                Err(io::Error::other("refused for the test"))
            };
            if spawned.is_ok() {
                started += 1;
            }
        }
        drop(tx);
        if started == 0 {
            // Not one thread: no call can run. Taking every call from the
            // queue gives each its error result below, rather than none.
            while let Some(chain) = chains.get(next.fetch_add(1, Ordering::SeqCst)) {
                for &index in chain {
                    finished(
                        index,
                        ToolResult {
                            text: NO_THREAD_RESULT.into(),
                            is_error: true,
                        },
                        sink,
                    );
                }
            }
        }
        // The workers that did start drain the whole queue between them.
        // When the last one ends, its sender goes and this loop ends.
        for progress in rx {
            match progress {
                Progress::Running(index) => sink(AgentEvent::ToolCallRunning {
                    id: calls[index].id.clone(),
                }),
                Progress::Done(index, result) => finished(index, result, sink),
            }
        }
    });
    calls
        .iter()
        .zip(results)
        .map(|(call, result)| {
            let result = result.unwrap_or_else(|| ToolResult {
                text: "The tool gave no result.".into(),
                is_error: true,
            });
            ContentBlock::ToolResult {
                tool_use_id: call.id.clone(),
                text: result.text,
                is_error: result.is_error,
            }
        })
        .collect()
}

/// What a worker reports to the thread that sends the events.
enum Progress {
    Running(usize),
    Done(usize, ToolResult),
}

/// Split the valid calls into chains by the document they name, each chain
/// in the reply's order, the chains in the order of their first call. The
/// document is the input's `"document"` when it is a string or a number.
/// Calls without one (for most tools: the front document) form one chain of
/// their own, and so do calls whose input is not an object, one each; the
/// invoker's own gate still orders what these do to a document that others
/// name.
fn chains(calls: &[Call], valid: &[usize]) -> Vec<Vec<usize>> {
    let mut chains: Vec<Vec<usize>> = Vec::new();
    let mut by_key: std::collections::HashMap<Option<String>, usize> =
        std::collections::HashMap::new();
    for &index in valid {
        let key = match &calls[index].input {
            Value::Object(map) => Some(match map.get("document") {
                Some(Value::String(id)) => Some(id.clone()),
                Some(Value::Number(id)) => Some(id.to_string()),
                _ => None,
            }),
            _ => None,
        };
        match key {
            Some(key) => {
                let at = *by_key.entry(key).or_insert_with(|| {
                    chains.push(Vec::new());
                    chains.len() - 1
                });
                chains[at].push(index);
            }
            None => chains.push(vec![index]),
        }
    }
    chains
}

/// The result for a call whose input was not a JSON object: the model is
/// told, with what it sent, so it can try again.
fn invalid_input(raw: &str) -> ToolResult {
    let mut quoted: String = raw.chars().take(MAX_QUOTED_INPUT).collect();
    if raw.chars().count() > MAX_QUOTED_INPUT {
        quoted.push('…');
    }
    ToolResult {
        text: format!(
            "INVALID_JSON: the tool input was not a valid JSON object, so the tool was not run. Send the call again with a JSON object as its input. Input received: {quoted}"
        ),
        is_error: true,
    }
}

/// Give every tool call that has no result one saying it was cancelled, so
/// the history is valid again after a stopped turn. The results go first
/// into the user message that follows the call, or into a new one.
fn answer_dangling_calls(conversation: &mut Vec<Message>) {
    let mut index = 0;
    while index < conversation.len() {
        if conversation[index].role == Role::Assistant {
            let answered: HashSet<String> = conversation
                .get(index + 1)
                .filter(|next| next.role == Role::User)
                .map(|next| {
                    next.content
                        .iter()
                        .filter_map(|block| match block {
                            ContentBlock::ToolResult { tool_use_id, .. } => {
                                Some(tool_use_id.clone())
                            }
                            _ => None,
                        })
                        .collect()
                })
                .unwrap_or_default();
            let missing: Vec<ContentBlock> = conversation[index]
                .tool_uses()
                .filter_map(|block| match block {
                    ContentBlock::ToolUse { id, .. } if !answered.contains(id) => {
                        Some(ContentBlock::ToolResult {
                            tool_use_id: id.clone(),
                            text: CANCELLED_RESULT.into(),
                            is_error: true,
                        })
                    }
                    _ => None,
                })
                .collect();
            if !missing.is_empty() {
                match conversation.get_mut(index + 1) {
                    Some(next) if next.role == Role::User => {
                        next.content.splice(0..0, missing);
                    }
                    _ => conversation.insert(index + 1, Message::user(missing)),
                }
            }
        }
        index += 1;
    }
}

/// Mask secrets in a message's text blocks; returns how many.
fn redact_message(message: &mut Message) -> usize {
    let mut count = 0;
    for block in &mut message.content {
        if let ContentBlock::Text { text } = block {
            let masked = redact(text);
            if masked.count > 0 {
                *text = masked.text;
                count += masked.count;
            }
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    mod stopping {
        use super::super::*;
        use aster_tools::{
            Approval, ApprovalRequest, Approver, Audit, CANCELLED_BY_CALLER, DocumentInfo, Host,
            Level, Policy, ToolSpec,
        };
        use serde_json::json;
        use std::sync::{Arc, Mutex};
        use std::time::Duration;

        struct OneDocument {
            runs: Mutex<usize>,
        }

        impl Host for OneDocument {
            fn documents(&self) -> Vec<DocumentInfo> {
                vec![DocumentInfo {
                    id: "1".into(),
                    title: "a.md".into(),
                    path: None,
                    kind: "markdown".into(),
                    modified: false,
                }]
            }
            fn run(
                &self,
                _: &ToolSpec,
                _: Option<&DocumentInfo>,
                _: &Value,
            ) -> Result<String, String> {
                *self.runs.lock().unwrap() += 1;
                Ok("done".into())
            }
        }

        /// Answers Allow, but only after the question was withdrawn or a
        /// second has passed; records what was withdrawn.
        #[derive(Default)]
        struct SlowApprover {
            asked: Mutex<usize>,
            withdrawn: Mutex<Vec<u64>>,
            gone: std::sync::Condvar,
        }

        impl Approver for SlowApprover {
            fn ask(&self, request: ApprovalRequest, _: Duration) -> Approval {
                let withdrawn = self.withdrawn.lock().unwrap();
                *self.asked.lock().unwrap() += 1;
                let _ = self
                    .gone
                    .wait_timeout_while(withdrawn, Duration::from_secs(5), |w| {
                        !w.contains(&request.id)
                    })
                    .unwrap();
                Approval::Allow
            }
            fn withdraw(&self, id: u64) {
                self.withdrawn.lock().unwrap().push(id);
                self.gone.notify_all();
            }
        }

        fn setup(level: Level) -> (Arc<Invoker>, Arc<OneDocument>, Arc<SlowApprover>) {
            let host = Arc::new(OneDocument {
                runs: Mutex::new(0),
            });
            let approver = Arc::new(SlowApprover::default());
            let mut policy = Policy::default();
            policy.grant("1", Some(level));
            let invoker = Arc::new(Invoker::new(
                Arc::new(Mutex::new(policy)),
                host.clone(),
                approver.clone(),
                Arc::new(Audit::in_memory()),
            ));
            (invoker, host, approver)
        }

        fn provider() -> ProviderConfig {
            ProviderConfig::from_preset("p", crate::provider::Preset::Custom)
        }

        #[test]
        fn calls_after_a_stop_are_not_run() {
            let (invoker, host, _) = setup(Level::Trusted);
            let stop = TurnStop::new();
            let executor = InvokerExecutor::new(&invoker, &provider(), "chat-1", stop.clone());
            let args = json!({"document": "1", "text": "x"});
            assert!(!executor.execute("insert_text", &args).is_error);
            assert_eq!(*host.runs.lock().unwrap(), 1);
            stop.stop(&invoker);
            let refused = executor.execute("insert_text", &args);
            assert!(refused.is_error);
            assert_eq!(refused.text, CANCELLED_BY_CALLER);
            assert_eq!(*host.runs.lock().unwrap(), 1, "nothing ran after the stop");
        }

        #[test]
        fn a_stop_withdraws_the_question_a_call_waits_on() {
            let (invoker, host, approver) = setup(Level::Ask);
            let stop = TurnStop::new();
            let waiting = {
                let (invoker, stop) = (invoker.clone(), stop.clone());
                std::thread::spawn(move || {
                    let executor = InvokerExecutor::new(&invoker, &provider(), "chat-1", stop);
                    executor.execute("insert_text", &json!({"document": "1", "text": "x"}))
                })
            };
            // Until the question is up.
            while *approver.asked.lock().unwrap() == 0 {
                std::thread::sleep(Duration::from_millis(10));
            }
            stop.stop(&invoker);
            let result = waiting.join().unwrap();
            assert!(result.is_error, "{result:?}");
            assert_eq!(approver.withdrawn.lock().unwrap().len(), 1);
            assert_eq!(*host.runs.lock().unwrap(), 0);
            assert!(stop.state().running.is_empty());
        }
    }
    use serde_json::json;

    fn tool_use(id: &str) -> ContentBlock {
        ContentBlock::ToolUse {
            id: id.into(),
            name: "list_documents".into(),
            input: json!({}),
            raw_input: None,
        }
    }

    #[test]
    fn dangling_calls_get_cancelled_results_before_the_new_message() {
        let mut conversation = vec![
            Message::user(vec![ContentBlock::text("Go")]),
            Message::assistant(vec![tool_use("a"), tool_use("b")]),
            Message::user(vec![ContentBlock::text("Never mind")]),
        ];
        answer_dangling_calls(&mut conversation);
        assert_eq!(conversation.len(), 3);
        let content = &conversation[2].content;
        assert_eq!(content.len(), 3);
        assert!(
            matches!(&content[0], ContentBlock::ToolResult { tool_use_id, text, is_error: true } if tool_use_id == "a" && text == CANCELLED_RESULT)
        );
        assert!(
            matches!(&content[1], ContentBlock::ToolResult { tool_use_id, .. } if tool_use_id == "b")
        );
        assert_eq!(content[2], ContentBlock::text("Never mind"));

        // An answered call is left alone, and a trailing call gets a new
        // message.
        let mut conversation = vec![
            Message::assistant(vec![tool_use("a")]),
            Message::user(vec![ContentBlock::ToolResult {
                tool_use_id: "a".into(),
                text: "ok".into(),
                is_error: false,
            }]),
            Message::assistant(vec![tool_use("b")]),
        ];
        answer_dangling_calls(&mut conversation);
        assert_eq!(conversation.len(), 4);
        assert_eq!(conversation[1].content.len(), 1);
        assert_eq!(conversation[3].role, Role::User);
    }

    #[test]
    fn invalid_input_is_quoted_back() {
        let result = invalid_input("{\"document\": ");
        assert!(result.is_error);
        assert!(result.text.starts_with("INVALID_JSON: "));
        assert!(result.text.ends_with("{\"document\": "));
    }

    fn calls(count: usize) -> Vec<Call> {
        (0..count)
            .map(|index| Call {
                id: format!("c{index}"),
                name: "list_documents".into(),
                input: json!({ "n": index }),
                raw_input: None,
            })
            .collect()
    }

    fn ids_and_texts(results: &[ContentBlock]) -> Vec<(String, String, bool)> {
        results
            .iter()
            .map(|block| match block {
                ContentBlock::ToolResult {
                    tool_use_id,
                    text,
                    is_error,
                } => (tool_use_id.clone(), text.clone(), *is_error),
                other => panic!("{other:?}"),
            })
            .collect()
    }

    fn echo(_: &str, input: &Value) -> ToolResult {
        ToolResult {
            text: input["n"].to_string(),
            is_error: false,
        }
    }

    #[test]
    fn if_no_thread_starts_every_call_gets_an_error_result() {
        let calls = calls(6);
        let mut events = Vec::new();
        let results = execute_with(&calls, &echo, false, &mut |e| events.push(e), 4, &|_| false);
        let results = ids_and_texts(&results);
        assert_eq!(results.len(), 6);
        for (index, (id, text, is_error)) in results.iter().enumerate() {
            assert_eq!(id, &format!("c{index}"));
            assert_eq!(text, NO_THREAD_RESULT);
            assert!(is_error);
        }
        let finished = events
            .iter()
            .filter(|event| matches!(event, AgentEvent::ToolCallFinished { .. }))
            .count();
        assert_eq!(finished, 6, "every started call is reported finished");
    }

    #[test]
    fn if_some_threads_start_they_run_every_call() {
        let calls = calls(9);
        // Only the first of four workers starts; it runs all nine calls.
        let results = execute_with(&calls, &echo, false, &mut |_| {}, 4, &|worker| worker == 0);
        let results = ids_and_texts(&results);
        for (index, (id, text, is_error)) in results.iter().enumerate() {
            assert_eq!(id, &format!("c{index}"));
            assert_eq!(text, &index.to_string());
            assert!(!is_error);
        }
    }

    fn call_on(id: &str, input: Value) -> Call {
        Call {
            id: id.into(),
            name: "list_documents".into(),
            input,
            raw_input: None,
        }
    }

    /// Runs the calls with a log of begin/end marks per call id.
    fn run_logged(
        calls: &[Call],
        pause: std::time::Duration,
        panic_on: Option<&'static str>,
    ) -> (Vec<ContentBlock>, Vec<String>, Vec<AgentEvent>) {
        let log = std::sync::Mutex::new(Vec::new());
        let executor = |_: &str, input: &Value| {
            let id = input["id"].as_str().unwrap().to_string();
            log.lock().unwrap().push(format!("begin {id}"));
            std::thread::sleep(pause);
            if panic_on == Some(id.as_str()) {
                log.lock().unwrap().push(format!("end {id}"));
                panic!("boom");
            }
            log.lock().unwrap().push(format!("end {id}"));
            ToolResult {
                text: id,
                is_error: false,
            }
        };
        let mut events = Vec::new();
        let results = execute_with(calls, &executor, false, &mut |e| events.push(e), 4, &|_| {
            true
        });
        (results, log.into_inner().unwrap(), events)
    }

    #[test]
    fn calls_on_one_document_run_in_reply_order_and_never_overlap() {
        for _ in 0..10 {
            let calls: Vec<Call> = (0..4)
                .map(|n| {
                    call_on(
                        &format!("c{n}"),
                        json!({"id": format!("c{n}"), "document": "1"}),
                    )
                })
                .collect();
            let (results, log, _) = run_logged(&calls, std::time::Duration::from_millis(5), None);
            assert_eq!(
                log,
                [
                    "begin c0", "end c0", "begin c1", "end c1", "begin c2", "end c2", "begin c3",
                    "end c3"
                ]
            );
            let results = ids_and_texts(&results);
            assert_eq!(results[3], ("c3".into(), "c3".into(), false));
        }
    }

    #[test]
    fn calls_on_two_documents_overlap() {
        let calls = vec![
            call_on("a", json!({"id": "a", "document": "1"})),
            call_on("b", json!({"id": "b", "document": "2"})),
        ];
        let (_, log, _) = run_logged(&calls, std::time::Duration::from_millis(150), None);
        let begins: Vec<&String> = log.iter().take(2).collect();
        assert!(
            begins.iter().all(|mark| mark.starts_with("begin")),
            "both began before either ended: {log:?}"
        );
    }

    #[test]
    fn a_number_names_a_document_like_its_string_and_a_missing_name_is_one_chain() {
        let calls = vec![
            call_on("a", json!({"id": "a", "document": 1})),
            call_on("b", json!({"id": "b", "document": "1"})),
            call_on("c", json!({"id": "c"})),
            call_on("d", json!({"id": "d"})),
            call_on("e", json!({"id": "e", "document": "2"})),
            Call {
                id: "f".into(),
                name: "x".into(),
                input: json!([1]),
                raw_input: None,
            },
        ];
        let valid: Vec<usize> = (0..calls.len()).collect();
        assert_eq!(
            chains(&calls, &valid),
            vec![vec![0, 1], vec![2, 3], vec![4], vec![5]]
        );
    }

    #[test]
    fn a_panic_in_a_chain_gives_that_call_an_error_and_the_rest_still_runs() {
        let calls: Vec<Call> = (0..3)
            .map(|n| {
                call_on(
                    &format!("c{n}"),
                    json!({"id": format!("c{n}"), "document": "1"}),
                )
            })
            .collect();
        let (results, log, _) = run_logged(&calls, std::time::Duration::ZERO, Some("c0"));
        let results = ids_and_texts(&results);
        assert!(results[0].2 && results[0].1 == "The tool failed unexpectedly.");
        assert_eq!(results[1], ("c1".into(), "c1".into(), false));
        assert_eq!(results[2], ("c2".into(), "c2".into(), false));
        assert_eq!(log.len(), 6);
    }

    #[test]
    fn running_comes_once_per_call_between_started_and_finished_in_chain_order() {
        let mut calls: Vec<Call> = (0..3)
            .map(|n| {
                call_on(
                    &format!("c{n}"),
                    json!({"id": format!("c{n}"), "document": "1"}),
                )
            })
            .collect();
        calls.push(Call {
            id: "bad".into(),
            name: "x".into(),
            input: json!({}),
            raw_input: Some("{".into()),
        });
        let (_, _, events) = run_logged(&calls, std::time::Duration::ZERO, None);
        let position = |wanted: &dyn Fn(&AgentEvent) -> bool| events.iter().position(wanted);
        let mut running_order = Vec::new();
        for id in ["c0", "c1", "c2"] {
            let started =
                position(&|e| matches!(e, AgentEvent::ToolCallStarted { id: i, .. } if i == id))
                    .unwrap();
            let running: Vec<usize> = events
                .iter()
                .enumerate()
                .filter(|(_, e)| matches!(e, AgentEvent::ToolCallRunning { id: i } if i == id))
                .map(|(at, _)| at)
                .collect();
            assert_eq!(running.len(), 1, "{id}");
            let finished =
                position(&|e| matches!(e, AgentEvent::ToolCallFinished { id: i, .. } if i == id))
                    .unwrap();
            assert!(started < running[0] && running[0] < finished, "{id}");
            running_order.push(running[0]);
        }
        assert!(running_order.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, AgentEvent::ToolCallRunning { id } if id == "bad"))
        );
    }

    #[test]
    fn no_calls_start_no_threads() {
        let results = execute_with(&[], &echo, false, &mut |_| {}, 4, &|_| {
            panic!("no thread needed")
        });
        assert!(results.is_empty());
    }
}

#[cfg(test)]
mod per_request_tools {
    use super::*;
    use crate::provider::{ModelInfo, ModelResponse, Preset};
    use std::sync::Mutex;

    /// Answers a tool call and then finishes; records the tool names of
    /// every request it gets.
    struct Scripted {
        config: ProviderConfig,
        seen: Mutex<Vec<Vec<String>>>,
    }

    impl Provider for Scripted {
        fn config(&self) -> &ProviderConfig {
            &self.config
        }
        fn stream(
            &self,
            request: &Request<'_>,
            _: &mut dyn FnMut(Piece<'_>),
            _: &AtomicBool,
        ) -> Result<ModelResponse, AiError> {
            let mut seen = self.seen.lock().unwrap();
            seen.push(request.tools.iter().map(|t| t.name.clone()).collect());
            Ok(if seen.len() == 1 {
                ModelResponse {
                    content: vec![ContentBlock::ToolUse {
                        id: "c1".into(),
                        name: "open_file".into(),
                        input: serde_json::json!({}),
                        raw_input: None,
                    }],
                    stop: StopReason::ToolUse,
                    usage: None,
                }
            } else {
                ModelResponse {
                    content: vec![ContentBlock::Text {
                        text: "done".into(),
                    }],
                    stop: StopReason::EndTurn,
                    usage: None,
                }
            })
        }
        fn list_models(&self, _: &AtomicBool) -> Result<Vec<ModelInfo>, AiError> {
            Ok(Vec::new())
        }
    }

    /// The tool list is asked for before every request, so what a tool call
    /// opened is offered at the next step.
    #[test]
    fn the_tool_list_is_asked_for_again_at_every_step() {
        let provider = Scripted {
            config: ProviderConfig::from_preset("p", Preset::Custom),
            seen: Mutex::new(Vec::new()),
        };
        let asked = AtomicUsize::new(0);
        let tools = || {
            let n = asked.fetch_add(1, Ordering::SeqCst);
            let names: &[&str] = if n == 0 { &["a"] } else { &["a", "b"] };
            names
                .iter()
                .map(|name| ToolDef {
                    name: (*name).into(),
                    description: String::new(),
                    schema: serde_json::json!({ "type": "object" }),
                })
                .collect()
        };
        let executor = |_: &str, _: &Value| ToolResult {
            text: "{}".into(),
            is_error: false,
        };
        let mut conversation = vec![Message::user(vec![ContentBlock::text("hello")])];
        let mut sink = |_: AgentEvent| {};
        let end = run_with_tools(
            &provider,
            &mut conversation,
            &tools,
            &executor,
            &AgentOptions::default(),
            &mut sink,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(end, TurnEnd::Finished);
        let seen = provider.seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0], ["a"]);
        assert_eq!(seen[1], ["a", "b"]);
    }

    /// The old entry point still sends one fixed list at every step.
    #[test]
    fn run_sends_the_same_list_at_every_step() {
        let provider = Scripted {
            config: ProviderConfig::from_preset("p", Preset::Custom),
            seen: Mutex::new(Vec::new()),
        };
        let list = vec![ToolDef {
            name: "a".into(),
            description: String::new(),
            schema: serde_json::json!({ "type": "object" }),
        }];
        let executor = |_: &str, _: &Value| ToolResult {
            text: "{}".into(),
            is_error: false,
        };
        let mut conversation = vec![Message::user(vec![ContentBlock::text("hello")])];
        run(
            &provider,
            &mut conversation,
            &list,
            &executor,
            &AgentOptions::default(),
            &mut |_| {},
            &AtomicBool::new(false),
        )
        .unwrap();
        let seen = provider.seen.lock().unwrap();
        assert_eq!(*seen, vec![vec!["a".to_owned()], vec!["a".to_owned()]]);
    }
}
