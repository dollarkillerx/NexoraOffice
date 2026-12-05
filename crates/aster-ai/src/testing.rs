//! A scripted fake of an OpenAI-compatible model server, for tests of this
//! crate and of the shell. It listens on 127.0.0.1 only, answers each
//! `POST …/chat/completions` with the next reply of a script, answers
//! `GET …/models` from a fixed list, and records every request. Nothing in
//! it touches the network or needs an API key. It is compiled only with the
//! cargo feature `testing`, which dev-dependencies switch on.
//!
//! ```ignore
//! use aster_ai::testing::{ChatReply, FakeServer, Reply, ToolCall};
//! let server = FakeServer::start(vec![
//!     Reply::chat(ChatReply::new().text("Looking.").tool_call(ToolCall::new("list_documents", "{}"))),
//!     Reply::chat(ChatReply::new().thinking("hmm").text("Done.")),
//! ]);
//! let mut config = ProviderConfig::from_preset("local", Preset::Custom);
//! config.base_url = server.base_url(); // "http://127.0.0.1:PORT/v1"
//! // run the agent against `connect(config, None)`, then:
//! assert_eq!(server.chat_requests().len(), 2);
//! ```
//!
//! A reply is a streamed chat ([`Reply::chat`]), the same as one JSON
//! completion for a server that does not stream ([`Reply::completion`]), an
//! error status ([`Reply::error`], [`Reply::status`]) or raw event lines
//! ([`Reply::raw`]). A chat is built from parts: text (in pieces, so a
//! `<think>` tag can be split), thinking in either field servers use, and
//! tool calls in each shape servers send them in ([`Shape`]), ended by any
//! finish reason and either a `[DONE]`, a plain close or a dropped
//! connection ([`End`]). When the script has run out the server answers
//! 500, so a test that asks too often fails visibly.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

/// The field a server puts its thinking in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThinkField {
    /// DeepSeek, vLLM, llama.cpp.
    ReasoningContent,
    /// OpenRouter, newer Ollama.
    Reasoning,
}

impl ThinkField {
    fn key(self) -> &'static str {
        match self {
            ThinkField::ReasoningContent => "reasoning_content",
            ThinkField::Reasoning => "reasoning",
        }
    }
}

/// How a tool call arrives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// An `index`, the id and the name first, the arguments in two pieces.
    Streamed,
    /// All of it in one chunk, with an `index`.
    Whole,
    /// All of it in one chunk, without an `index` (and so without a way to
    /// tell calls apart but their ids and names).
    WholeNoIndex,
}

#[derive(Clone, Debug)]
pub struct ToolCall {
    pub id: Option<String>,
    pub name: String,
    pub arguments: String,
    pub shape: Shape,
}

impl ToolCall {
    /// A streamed call without an id; `arguments` is the JSON text, which
    /// may be invalid on purpose.
    pub fn new(name: &str, arguments: &str) -> Self {
        Self {
            id: None,
            name: name.into(),
            arguments: arguments.into(),
            shape: Shape::Streamed,
        }
    }

    pub fn id(mut self, id: &str) -> Self {
        self.id = Some(id.into());
        self
    }

    pub fn shape(mut self, shape: Shape) -> Self {
        self.shape = shape;
        self
    }
}

/// The `finish_reason` of the last chunk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Finish {
    /// `tool_calls` when the reply has calls, otherwise `stop`.
    Auto,
    Reason(String),
    /// A null `finish_reason`.
    Missing,
}

/// How the stream ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// `data: [DONE]`, then a clean close.
    Done,
    /// A clean close without `[DONE]`.
    Close,
    /// The connection drops without ending the body.
    Cut,
}

#[derive(Clone, Debug)]
enum Part {
    Text(Vec<String>),
    Thinking(ThinkField, String),
    Call(ToolCall),
}

#[derive(Clone, Debug)]
pub struct ChatReply {
    parts: Vec<Part>,
    finish: Finish,
    end: End,
    usage: Option<(u64, u64, u64)>,
}

impl Default for ChatReply {
    fn default() -> Self {
        Self::new()
    }
}

fn halves(text: &str) -> (&str, &str) {
    let middle = (0..=text.len() / 2)
        .rev()
        .find(|at| text.is_char_boundary(*at))
        .unwrap_or(0);
    text.split_at(middle)
}

impl ChatReply {
    pub fn new() -> Self {
        Self {
            parts: Vec::new(),
            finish: Finish::Auto,
            end: End::Done,
            usage: None,
        }
    }

    /// Text in one piece (the fake cuts it in two so words arrive split).
    pub fn text(mut self, text: &str) -> Self {
        let (a, b) = halves(text);
        self.parts
            .push(Part::Text(vec![a.to_string(), b.to_string()]));
        self
    }

    /// Text in the pieces given, one chunk each.
    pub fn text_pieces(mut self, pieces: &[&str]) -> Self {
        self.parts
            .push(Part::Text(pieces.iter().map(|p| p.to_string()).collect()));
        self
    }

    /// Thinking in `reasoning_content`.
    pub fn thinking(self, text: &str) -> Self {
        self.thinking_in(ThinkField::ReasoningContent, text)
    }

    pub fn thinking_in(mut self, field: ThinkField, text: &str) -> Self {
        self.parts.push(Part::Thinking(field, text.into()));
        self
    }

    pub fn tool_call(mut self, call: ToolCall) -> Self {
        self.parts.push(Part::Call(call));
        self
    }

    pub fn finish(mut self, reason: &str) -> Self {
        self.finish = Finish::Reason(reason.into());
        self
    }

    pub fn no_finish_reason(mut self) -> Self {
        self.finish = Finish::Missing;
        self
    }

    pub fn end(mut self, end: End) -> Self {
        self.end = end;
        self
    }

    /// Report token usage, in a last chunk of its own (a completion has it
    /// at the top): prompt, completion and cached prompt tokens.
    pub fn usage(mut self, prompt: u64, completion: u64, cached: u64) -> Self {
        self.usage = Some((prompt, completion, cached));
        self
    }

    fn usage_value(&self) -> Option<Value> {
        self.usage.map(|(prompt, completion, cached)| {
            json!({
                "prompt_tokens": prompt,
                "completion_tokens": completion,
                "total_tokens": prompt + completion,
                "prompt_tokens_details": {"cached_tokens": cached},
            })
        })
    }

    fn finish_value(&self) -> Value {
        match &self.finish {
            Finish::Missing => Value::Null,
            Finish::Reason(reason) => json!(reason),
            Finish::Auto => {
                if self.parts.iter().any(|p| matches!(p, Part::Call(_))) {
                    json!("tool_calls")
                } else {
                    json!("stop")
                }
            }
        }
    }

    fn events(&self) -> Vec<String> {
        let chunk = |delta: Value, finish: Value| {
            format!(
                "data: {}\n\n",
                json!({"id": "fake-1", "object": "chat.completion.chunk", "choices": [{"index": 0, "delta": delta, "finish_reason": finish}]})
            )
        };
        let mut events = vec![chunk(json!({"role": "assistant"}), Value::Null)];
        let mut index = 0;
        for part in &self.parts {
            match part {
                Part::Text(pieces) => {
                    for piece in pieces.iter().filter(|p| !p.is_empty()) {
                        events.push(chunk(json!({"content": piece}), Value::Null));
                    }
                }
                Part::Thinking(field, text) => {
                    events.push(chunk(json!({field.key(): text}), Value::Null));
                }
                Part::Call(call) => {
                    let mut piece = json!({"type": "function"});
                    if let Some(id) = &call.id {
                        piece["id"] = json!(id);
                    }
                    if call.shape != Shape::WholeNoIndex {
                        piece["index"] = json!(index);
                    }
                    match call.shape {
                        Shape::Streamed => {
                            piece["function"] = json!({"name": call.name, "arguments": ""});
                            events.push(chunk(json!({"tool_calls": [piece]}), Value::Null));
                            let (a, b) = halves(&call.arguments);
                            for part in [a, b] {
                                if part.is_empty() {
                                    continue;
                                }
                                events.push(chunk(
                                    json!({"tool_calls": [{"index": index, "function": {"arguments": part}}]}),
                                    Value::Null,
                                ));
                            }
                        }
                        Shape::Whole | Shape::WholeNoIndex => {
                            piece["function"] =
                                json!({"name": call.name, "arguments": call.arguments});
                            events.push(chunk(json!({"tool_calls": [piece]}), Value::Null));
                        }
                    }
                    index += 1;
                }
            }
        }
        events.push(chunk(json!({}), self.finish_value()));
        if let Some(usage) = self.usage_value() {
            events.push(format!(
                "data: {}\n\n",
                json!({"id": "fake-1", "object": "chat.completion.chunk", "choices": [], "usage": usage})
            ));
        }
        if self.end == End::Done {
            events.push("data: [DONE]\n\n".into());
        }
        events
    }

    /// The same reply as one JSON completion.
    fn completion(&self) -> Value {
        let mut text = String::new();
        let mut message = json!({"role": "assistant"});
        let mut calls = Vec::new();
        for part in &self.parts {
            match part {
                Part::Text(pieces) => text.extend(pieces.iter().map(String::as_str)),
                Part::Thinking(field, thinking) => message[field.key()] = json!(thinking),
                Part::Call(call) => calls.push(json!({
                    "id": call.id.clone().unwrap_or_else(|| format!("call_{}", calls.len())),
                    "type": "function",
                    "function": {"name": call.name, "arguments": call.arguments},
                })),
            }
        }
        message["content"] = json!(text);
        if !calls.is_empty() {
            message["tool_calls"] = Value::Array(calls);
        }
        let mut completion = json!({"id": "fake-1", "object": "chat.completion", "choices": [{"index": 0, "message": message, "finish_reason": self.finish_value()}]});
        if let Some(usage) = self.usage_value() {
            completion["usage"] = usage;
        }
        completion
    }
}

/// One scripted answer.
#[derive(Clone, Debug)]
pub enum Reply {
    Chat(ChatReply),
    Completion(ChatReply),
    Status {
        status: u16,
        body: String,
    },
    /// An error status with extra header lines (`name: value`).
    StatusWith {
        status: u16,
        body: String,
        headers: Vec<String>,
    },
    /// The connection is closed without a word.
    Reset,
    Raw(Vec<String>),
}

impl Reply {
    pub fn chat(reply: ChatReply) -> Self {
        Reply::Chat(reply)
    }

    /// One JSON completion, as a server that does not stream answers.
    pub fn completion(reply: ChatReply) -> Self {
        Reply::Completion(reply)
    }

    pub fn status(status: u16, body: &str) -> Self {
        Reply::Status {
            status,
            body: body.into(),
        }
    }

    /// A busy server: an error with a `retry-after` header line, as
    /// `retry-after: 3` or `retry-after: <HTTP date>`.
    pub fn busy(status: u16, retry_after_line: &str) -> Self {
        Reply::StatusWith {
            status,
            body: json!({ "error": "busy" }).to_string(),
            headers: vec![retry_after_line.to_string()],
        }
    }

    /// The server takes the request and closes the connection.
    pub fn reset() -> Self {
        Reply::Reset
    }

    /// An error as Ollama words it: `{"error": "…"}`.
    pub fn error(status: u16, message: &str) -> Self {
        Reply::Status {
            status,
            body: json!({ "error": message }).to_string(),
        }
    }

    /// Event lines exactly as given (each must carry its own `\n\n`).
    pub fn raw(events: Vec<String>) -> Self {
        Reply::Raw(events)
    }
}

#[derive(Clone, Debug)]
pub struct Recorded {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Recorded {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    pub fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or(Value::Null)
    }
}

struct State {
    script: Vec<Reply>,
    next: usize,
    models: Vec<String>,
    recorded: Vec<Recorded>,
}

pub struct FakeServer {
    address: String,
    state: Arc<Mutex<State>>,
    stop: Arc<AtomicBool>,
}

impl FakeServer {
    pub fn start(script: Vec<Reply>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind 127.0.0.1");
        let address = listener.local_addr().expect("address").to_string();
        let state = Arc::new(Mutex::new(State {
            script,
            next: 0,
            models: vec!["fake-model".into()],
            recorded: Vec::new(),
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let (shared, halt) = (state.clone(), stop.clone());
        thread::spawn(move || {
            for stream in listener.incoming() {
                if halt.load(Ordering::SeqCst) {
                    return;
                }
                let Ok(stream) = stream else { continue };
                let shared = shared.clone();
                thread::spawn(move || {
                    let _ = serve(stream, &shared);
                });
            }
        });
        Self {
            address,
            state,
            stop,
        }
    }

    /// `http://127.0.0.1:PORT`.
    pub fn origin(&self) -> String {
        format!("http://{}", self.address)
    }

    /// `http://127.0.0.1:PORT/v1`, the address a provider is set to.
    pub fn base_url(&self) -> String {
        format!("{}/v1", self.origin())
    }

    /// The models `GET /v1/models` lists.
    pub fn set_models(&self, models: &[&str]) {
        self.state.lock().unwrap().models = models.iter().map(|m| m.to_string()).collect();
    }

    /// Add replies to the end of the script.
    pub fn push(&self, replies: Vec<Reply>) {
        self.state.lock().unwrap().script.extend(replies);
    }

    pub fn requests(&self) -> Vec<Recorded> {
        self.state.lock().unwrap().recorded.clone()
    }

    /// The requests that were chat completions.
    pub fn chat_requests(&self) -> Vec<Recorded> {
        self.requests()
            .into_iter()
            .filter(|request| request.path.ends_with("/chat/completions"))
            .collect()
    }
}

impl Drop for FakeServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wake the accept loop so it sees the flag.
        let _ = TcpStream::connect(&self.address);
    }
}

fn read_request(stream: &TcpStream) -> Option<Recorded> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut parts = line.split_whitespace();
    let method = parts.next()?.to_string();
    let path = parts.next()?.to_string();
    let mut headers = Vec::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        let (name, value) = line.split_once(':')?;
        headers.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
    }
    let length: usize = headers
        .iter()
        .find(|(name, _)| name == "content-length")
        .and_then(|(_, value)| value.parse().ok())
        .unwrap_or(0);
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    Some(Recorded {
        method,
        path,
        headers,
        body: String::from_utf8_lossy(&body).into_owned(),
    })
}

fn serve(stream: TcpStream, state: &Mutex<State>) -> std::io::Result<()> {
    let Some(request) = read_request(&stream) else {
        return Ok(());
    };
    let reply = {
        let mut state = state.lock().unwrap();
        state.recorded.push(request.clone());
        if request.method == "GET" && request.path.ends_with("/models") {
            let data: Vec<Value> = state
                .models
                .iter()
                .map(|id| json!({"id": id, "object": "model"}))
                .collect();
            Reply::Status {
                status: 200,
                body: json!({"object": "list", "data": data}).to_string(),
            }
        } else {
            let reply = state.script.get(state.next).cloned();
            state.next += 1;
            reply.unwrap_or_else(|| {
                Reply::error(500, "the fake server's script has no more replies")
            })
        }
    };
    write_reply(stream, reply)
}

fn write_reply(mut stream: TcpStream, reply: Reply) -> std::io::Result<()> {
    fn whole(
        stream: &mut TcpStream,
        status: u16,
        extra: &[String],
        body: &str,
    ) -> std::io::Result<()> {
        let extra: String = extra.iter().map(|line| format!("{line}\r\n")).collect();
        write!(
            stream,
            "HTTP/1.1 {status} Fake\r\nContent-Type: application/json\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }
    match reply {
        Reply::Status { status, body } => whole(&mut stream, status, &[], &body)?,
        Reply::StatusWith {
            status,
            body,
            headers,
        } => whole(&mut stream, status, &headers, &body)?,
        Reply::Reset => return Ok(()),
        Reply::Completion(reply) => whole(&mut stream, 200, &[], &reply.completion().to_string())?,
        Reply::Chat(chat) => stream_events(&mut stream, &chat.events(), chat.end)?,
        Reply::Raw(events) => stream_events(&mut stream, &events, End::Close)?,
    }
    stream.flush()
}

fn stream_events(stream: &mut TcpStream, events: &[String], end: End) -> std::io::Result<()> {
    stream.write_all(
        b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
    )?;
    for event in events {
        // Each event in three pieces, so lines arrive split.
        let bytes = event.as_bytes();
        let third = (bytes.len() / 3).max(1);
        for piece in bytes.chunks(third) {
            write!(stream, "{:x}\r\n", piece.len())?;
            stream.write_all(piece)?;
            stream.write_all(b"\r\n")?;
            stream.flush()?;
            thread::sleep(Duration::from_millis(1));
        }
    }
    if end != End::Cut {
        stream.write_all(b"0\r\n\r\n")?;
    }
    Ok(())
}
