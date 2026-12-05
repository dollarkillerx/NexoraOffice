//! The audit log: one record for every tool call, whoever made it and
//! however it ended. Records go to a JSON Lines file (one object per line,
//! only ever appended) and the latest few hundred stay in memory for the
//! interface. Text arguments are recorded by their length only.
//! [`read_page`] reads the file back from its end, page by page, for the
//! activity page.

use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value, json};

/// How many records the interface can look back on.
const KEPT: usize = 500;

/// Arguments whose values are recorded as a length only: they hold the
/// user's text.
const TEXT_ARGUMENTS: &[&str] = &[
    "text", "find", "replace", "query", "title", "phrase", "link", "notes",
];

#[derive(Clone, Debug, PartialEq)]
pub struct AuditRecord {
    /// Milliseconds since the Unix epoch.
    pub time: u64,
    /// `mcp:<client>` or `ai:<provider>/<model>`.
    pub caller: String,
    pub tool: String,
    /// The document's title, if the call named one.
    pub document: Option<String>,
    /// `allow`, `ask`, `deny`, `hidden` or `invalid`.
    pub verdict: &'static str,
    /// The user's answer, for calls that were asked about.
    pub approval: Option<&'static str>,
    pub ok: bool,
    pub error: Option<String>,
    /// The arguments, text ones as their length.
    pub arguments: Value,
}

impl AuditRecord {
    fn to_json(&self) -> Value {
        json!({
            "time": self.time,
            "caller": self.caller,
            "tool": self.tool,
            "document": self.document,
            "verdict": self.verdict,
            "approval": self.approval,
            "ok": self.ok,
            "error": self.error,
            "arguments": self.arguments,
        })
    }
}

/// The arguments as they are recorded: the user's text replaced by its
/// length in characters, and any list or object (the rows of cells a
/// write carries, say) by its size, since it can hold text too.
pub fn summarise(args: &Value) -> Value {
    let Some(object) = args.as_object() else {
        return Value::Null;
    };
    let mut out = Map::new();
    for (name, value) in object {
        let value = match value {
            Value::String(text) if TEXT_ARGUMENTS.contains(&name.as_str()) => {
                json!({ "chars": text.chars().count() })
            }
            Value::Array(items) => json!({ "items": items.len() }),
            Value::Object(fields) => json!({ "fields": fields.len() }),
            _ => value.clone(),
        };
        out.insert(name.clone(), value);
    }
    Value::Object(out)
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

#[derive(Debug, Default)]
pub struct Audit {
    file: Option<Mutex<File>>,
    recent: Mutex<VecDeque<AuditRecord>>,
}

impl Audit {
    /// An audit log that keeps records in memory only.
    pub fn in_memory() -> Self {
        Self::default()
    }

    /// An audit log appending to `path`, created if missing.
    pub fn open(path: &Path) -> std::io::Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut options = OpenOptions::new();
        options.create(true).append(true);
        // Only the user may read what their assistant and clients did.
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let file = options.open(path)?;
        #[cfg(unix)]
        std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
        Ok(Self {
            file: Some(Mutex::new(file)),
            recent: Mutex::new(VecDeque::new()),
        })
    }

    pub fn record(&self, record: AuditRecord) {
        if let Some(file) = &self.file
            && let Ok(mut file) = file.lock()
        {
            // A full disk must not stop the tool from answering.
            let _ = writeln!(file, "{}", record.to_json());
        }
        if let Ok(mut recent) = self.recent.lock() {
            if recent.len() == KEPT {
                recent.pop_front();
            }
            recent.push_back(record);
        }
    }

    /// The latest records, oldest first.
    pub fn recent(&self) -> Vec<AuditRecord> {
        self.recent
            .lock()
            .map(|recent| recent.iter().cloned().collect())
            .unwrap_or_default()
    }
}

// --- Reading the log back ----------------------------------------------------

/// Most bytes of one line the reader keeps; a longer line is skipped. A
/// record is a few hundred bytes.
const MAX_LINE: usize = 64 * 1024;
/// How many bytes the reader takes from the file at once.
const CHUNK: usize = 64 * 1024;
/// Most lines one [`read_page`] call looks at, whatever the filter keeps.
pub const MAX_SCAN: usize = 5000;

/// Who made a call, as the log names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Caller {
    /// The built-in assistant, with the provider and model it used.
    Assistant { provider: String, model: String },
    /// An MCP client, by the name it gave.
    Mcp(String),
    /// Anything else the log may hold.
    Other(String),
}

impl Caller {
    pub fn parse(text: &str) -> Self {
        if let Some(name) = text.strip_prefix("mcp:") {
            Caller::Mcp(name.to_owned())
        } else if let Some(rest) = text.strip_prefix("ai:") {
            let (provider, model) = rest.split_once('/').unwrap_or((rest, ""));
            Caller::Assistant {
                provider: provider.to_owned(),
                model: model.to_owned(),
            }
        } else {
            Caller::Other(text.to_owned())
        }
    }
}

/// How a call ended, from what the log records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Policy let it run and it did.
    Allowed,
    /// The user said yes to the question and it ran.
    Approved,
    /// Policy or the user refused it, or the question timed out.
    Denied,
    /// The caller may not see the document.
    Hidden,
    /// It was let through but failed (or its arguments were invalid).
    Failed,
    /// The caller or the client cancelled it.
    Cancelled,
}

impl Outcome {
    pub const ALL: [Outcome; 6] = [
        Outcome::Allowed,
        Outcome::Approved,
        Outcome::Denied,
        Outcome::Hidden,
        Outcome::Failed,
        Outcome::Cancelled,
    ];

    fn of(verdict: &str, approval: Option<&str>, ok: bool, error: Option<&str>) -> Self {
        let cancelled = approval == Some("cancelled")
            || matches!(
                error,
                Some(crate::invoke::CANCELLED_BY_CLIENT | crate::invoke::CANCELLED_BY_CALLER)
            );
        if cancelled {
            return Outcome::Cancelled;
        }
        match (verdict, approval) {
            ("hidden", _) => Outcome::Hidden,
            ("deny", _) | (_, Some("deny" | "timed_out")) => Outcome::Denied,
            _ if !ok => Outcome::Failed,
            ("ask", Some(_)) => Outcome::Approved,
            _ => Outcome::Allowed,
        }
    }
}

/// One record as the viewer shows it. What the log never held (the text
/// of an argument, how long the call took) is not here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuditEntry {
    /// Milliseconds since the Unix epoch.
    pub time: u64,
    pub caller: Caller,
    pub tool: String,
    pub document: Option<String>,
    pub outcome: Outcome,
}

impl AuditEntry {
    /// `None` for a line that is not a record.
    pub fn parse(line: &[u8]) -> Option<Self> {
        let value: Value = serde_json::from_slice(line).ok()?;
        let object = value.as_object()?;
        let text = |key: &str| object.get(key).and_then(Value::as_str);
        Some(AuditEntry {
            time: object.get("time")?.as_u64()?,
            caller: Caller::parse(text("caller")?),
            tool: text("tool")?.to_owned(),
            document: text("document").map(str::to_owned),
            outcome: Outcome::of(
                text("verdict").unwrap_or_default(),
                text("approval"),
                object.get("ok").and_then(Value::as_bool).unwrap_or(false),
                text("error"),
            ),
        })
    }
}

/// Which records [`read_page`] keeps.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub who: Who,
    pub outcome: Option<Outcome>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Who {
    #[default]
    Everyone,
    Assistant,
    /// One MCP client, by name.
    Client(String),
}

impl Filter {
    pub fn keeps(&self, entry: &AuditEntry) -> bool {
        let who = match (&self.who, &entry.caller) {
            (Who::Everyone, _) | (Who::Assistant, Caller::Assistant { .. }) => true,
            (Who::Client(name), Caller::Mcp(client)) => name == client,
            _ => false,
        };
        who && self.outcome.is_none_or(|outcome| outcome == entry.outcome)
    }
}

/// One step back through the log.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    /// The records kept, newest first.
    pub entries: Vec<AuditEntry>,
    /// Where to go on: pass it as `before` for older records. `None` when
    /// the start of the file has been reached.
    pub next: Option<u64>,
    /// Lines looked at that were not records.
    pub broken: usize,
    /// The MCP clients named by every record looked at, kept or not, in
    /// the order met.
    pub clients: Vec<String>,
}

/// Lines of the file from an offset backwards, newest first, each with the
/// offset it starts at; `None` for a line too long to keep.
struct Backwards<R> {
    file: R,
    /// Everything before this offset is still to be read.
    pos: u64,
    /// The end of a line whose start is not read yet.
    tail: Vec<u8>,
    /// The line being read was too long: its end was dropped.
    over: bool,
    /// Complete lines, the oldest first (so `pop` gives the newest).
    queue: Vec<(u64, Option<Vec<u8>>)>,
}

impl<R: std::io::Read + std::io::Seek> Backwards<R> {
    fn new(file: R, end: u64) -> Self {
        Self {
            file,
            pos: end,
            tail: Vec::new(),
            over: false,
            queue: Vec::new(),
        }
    }

    fn next_line(&mut self) -> std::io::Result<Option<(u64, Option<Vec<u8>>)>> {
        use std::io::SeekFrom;
        loop {
            if let Some(line) = self.queue.pop() {
                return Ok(Some(line));
            }
            if self.pos == 0 {
                let line = if self.over {
                    Some((0, None))
                } else if self.tail.is_empty() {
                    None
                } else {
                    Some((0, Some(std::mem::take(&mut self.tail))))
                };
                self.over = false;
                return Ok(line);
            }
            let size = self.pos.min(CHUNK as u64) as usize;
            self.pos -= size as u64;
            let mut buf = vec![0; size];
            self.file.seek(SeekFrom::Start(self.pos))?;
            self.file.read_exact(&mut buf)?;
            buf.append(&mut self.tail);
            let Some(first) = buf.iter().position(|byte| *byte == b'\n') else {
                // No line break: all of it belongs to the line in progress.
                if self.over || buf.len() > MAX_LINE {
                    buf.clear();
                    self.over = true;
                }
                self.tail = buf;
                continue;
            };
            let mut offset = self.pos + first as u64 + 1;
            let mut lines = Vec::new();
            for segment in buf[first + 1..].split(|byte| *byte == b'\n') {
                lines.push((
                    offset,
                    (segment.len() <= MAX_LINE).then(|| segment.to_vec()),
                ));
                offset += segment.len() as u64 + 1;
            }
            // The last segment is the line whose end was dropped, if any.
            if self.over
                && let Some(last) = lines.last_mut()
            {
                last.1 = None;
            }
            self.over = false;
            self.tail = buf[..first].to_vec();
            if self.tail.len() > MAX_LINE {
                self.tail.clear();
                self.over = true;
            }
            self.queue = lines;
        }
    }
}

/// Read one page of the log at `path`, newest records first, starting
/// before byte `before` (the file's end if `None`). It stops after `limit`
/// records that pass `filter`, or after [`MAX_SCAN`] lines, or at the start
/// of the file; `Page::next` says where to continue. A line that is not a
/// record, or is too long, is skipped and counted.
pub fn read_page(
    path: &Path,
    before: Option<u64>,
    limit: usize,
    filter: &Filter,
) -> std::io::Result<Page> {
    let file = File::open(path)?;
    let length = file.metadata()?.len();
    let end = before.map_or(length, |before| before.min(length));
    let mut lines = Backwards::new(file, end);
    let mut page = Page::default();
    let mut scanned = 0;
    let mut reached = end == 0;
    while page.entries.len() < limit.max(1) && scanned < MAX_SCAN {
        let Some((start, line)) = lines.next_line()? else {
            reached = true;
            break;
        };
        reached = start == 0;
        page.next = Some(start);
        if line
            .as_deref()
            .is_some_and(|line| line.trim_ascii().is_empty())
        {
            continue;
        }
        scanned += 1;
        match line.as_deref().and_then(AuditEntry::parse) {
            Some(entry) => {
                if let Caller::Mcp(name) = &entry.caller
                    && !page.clients.contains(name)
                {
                    page.clients.push(name.clone());
                }
                if filter.keeps(&entry) {
                    page.entries.push(entry);
                }
            }
            None => page.broken += 1,
        }
    }
    if reached {
        page.next = None;
    }
    Ok(page)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_log(dir: &Path, lines: &[String]) -> std::path::PathBuf {
        let path = dir.join("tools.jsonl");
        std::fs::write(&path, lines.join("\n") + "\n").unwrap();
        path
    }

    fn line(time: u64, caller: &str, verdict: &str, approval: Option<&str>, ok: bool) -> String {
        json!({"time": time, "caller": caller, "tool": "read_document", "document": "笔记.md",
               "verdict": verdict, "approval": approval, "ok": ok, "error": null, "arguments": {}})
        .to_string()
    }

    fn times(page: &Page) -> Vec<u64> {
        page.entries.iter().map(|entry| entry.time).collect()
    }

    #[test]
    fn the_log_is_read_from_the_end_in_pages() {
        let dir = tempfile::tempdir().unwrap();
        let lines: Vec<String> = (1..=10)
            .map(|time| line(time, "ai:p/m", "allow", None, true))
            .collect();
        let path = write_log(dir.path(), &lines);
        let first = read_page(&path, None, 4, &Filter::default()).unwrap();
        assert_eq!(times(&first), [10, 9, 8, 7]);
        let second = read_page(&path, first.next, 4, &Filter::default()).unwrap();
        assert_eq!(times(&second), [6, 5, 4, 3]);
        let third = read_page(&path, second.next, 4, &Filter::default()).unwrap();
        assert_eq!(times(&third), [2, 1]);
        assert_eq!(third.next, None);
        assert!(first.next.is_some_and(|at| at > 0));
    }

    #[test]
    fn long_lines_across_chunks_do_not_lose_records() {
        let dir = tempfile::tempdir().unwrap();
        let lines = vec![
            line(1, "ai:p/m", "allow", None, true),
            "x".repeat(MAX_LINE * 2 + 5),
            line(2, "mcp:Zed", "allow", None, true),
            "y".repeat(MAX_LINE + CHUNK + 7),
            line(3, "ai:p/m", "allow", None, true),
        ];
        let path = write_log(dir.path(), &lines);
        let page = read_page(&path, None, 10, &Filter::default()).unwrap();
        assert_eq!(times(&page), [3, 2, 1]);
        assert_eq!(page.broken, 2);
        assert_eq!(page.next, None);
    }

    #[test]
    fn a_broken_line_and_a_cut_last_line_are_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tools.jsonl");
        let text = format!(
            "{}\nnot json\n{{\"time\": 5}}\n{}\n{{\"time\": 9, \"cal",
            line(1, "ai:p/m", "allow", None, true),
            line(2, "ai:p/m", "allow", None, true),
        );
        std::fs::write(&path, text).unwrap();
        let page = read_page(&path, None, 10, &Filter::default()).unwrap();
        assert_eq!(times(&page), [2, 1]);
        assert_eq!(page.broken, 3);
        std::fs::write(&path, "{}").unwrap();
        let page = read_page(&path, None, 10, &Filter::default()).unwrap();
        assert!(page.entries.is_empty());
        std::fs::write(&path, "").unwrap();
        let page = read_page(&path, None, 10, &Filter::default()).unwrap();
        assert_eq!(page, Page::default());
    }

    #[test]
    fn outcomes_follow_the_record() {
        let of = Outcome::of;
        assert_eq!(of("allow", None, true, None), Outcome::Allowed);
        assert_eq!(of("ask", Some("allow"), true, None), Outcome::Approved);
        assert_eq!(
            of("ask", Some("allow_session"), true, None),
            Outcome::Approved
        );
        assert_eq!(of("ask", Some("deny"), false, None), Outcome::Denied);
        assert_eq!(of("ask", Some("timed_out"), false, None), Outcome::Denied);
        assert_eq!(of("deny", None, false, None), Outcome::Denied);
        assert_eq!(of("hidden", None, false, None), Outcome::Hidden);
        assert_eq!(of("allow", None, false, Some("e")), Outcome::Failed);
        assert_eq!(of("invalid", None, false, None), Outcome::Failed);
        assert_eq!(of("ask", Some("allow"), false, Some("e")), Outcome::Failed);
        assert_eq!(
            of("ask", Some("cancelled"), false, None),
            Outcome::Cancelled
        );
        assert_eq!(
            of(
                "allow",
                None,
                false,
                Some(crate::invoke::CANCELLED_BY_CLIENT)
            ),
            Outcome::Cancelled
        );
    }

    #[test]
    fn filters_pick_who_and_how_it_ended() {
        let dir = tempfile::tempdir().unwrap();
        let lines = vec![
            line(1, "mcp:Cursor", "allow", None, true),
            line(2, "ai:ollama/llama", "ask", Some("deny"), false),
            line(3, "mcp:Zed", "hidden", None, false),
            line(4, "mcp:Cursor", "allow", None, true),
            line(5, "ai:ollama/llama", "allow", None, true),
        ];
        let path = write_log(dir.path(), &lines);
        let filter = Filter {
            who: Who::Assistant,
            outcome: None,
        };
        let page = read_page(&path, None, 10, &filter).unwrap();
        assert_eq!(times(&page), [5, 2]);
        // The clients are listed whatever the filter keeps.
        assert_eq!(page.clients, ["Cursor", "Zed"]);
        let filter = Filter {
            who: Who::Client("Cursor".into()),
            outcome: Some(Outcome::Allowed),
        };
        assert_eq!(times(&read_page(&path, None, 10, &filter).unwrap()), [4, 1]);
        let filter = Filter {
            who: Who::Everyone,
            outcome: Some(Outcome::Denied),
        };
        let page = read_page(&path, None, 10, &filter).unwrap();
        assert_eq!(times(&page), [2]);
        assert_eq!(
            page.entries[0].caller,
            Caller::Assistant {
                provider: "ollama".into(),
                model: "llama".into()
            }
        );
    }

    #[test]
    fn a_filter_that_keeps_nothing_still_moves_on() {
        let dir = tempfile::tempdir().unwrap();
        let lines: Vec<String> = (1..=(MAX_SCAN as u64 + 10))
            .map(|time| line(time, "ai:p/m", "allow", None, true))
            .collect();
        let path = write_log(dir.path(), &lines);
        let filter = Filter {
            who: Who::Client("nobody".into()),
            outcome: None,
        };
        let page = read_page(&path, None, 10, &filter).unwrap();
        assert!(page.entries.is_empty());
        assert!(page.next.is_some());
        let page = read_page(&path, page.next, 10, &filter).unwrap();
        assert_eq!(page.next, None);
    }

    fn record(tool: &str) -> AuditRecord {
        AuditRecord {
            time: 1,
            caller: "ai:test/model".to_owned(),
            tool: tool.to_owned(),
            document: Some("笔记.md".to_owned()),
            verdict: "allow",
            approval: None,
            ok: true,
            error: None,
            arguments: summarise(&json!({"document": "1", "text": "你好世界"})),
        }
    }

    #[test]
    fn text_arguments_are_recorded_by_length() {
        let summary = summarise(&json!({"document": "1", "text": "你好世界", "line": 3}));
        assert_eq!(
            summary,
            json!({"document": "1", "text": {"chars": 4}, "line": 3})
        );
    }

    #[test]
    fn the_phrase_and_link_of_a_word_edit_are_recorded_by_length() {
        let summary = summarise(&json!({
            "document": "1", "block": 2, "phrase": "機密の語句", "link": "https://example.com/?k=secret", "bold": true
        }));
        assert_eq!(
            summary,
            json!({"document": "1", "block": 2, "phrase": {"chars": 5}, "link": {"chars": 29}, "bold": true})
        );
        assert!(!summary.to_string().contains("secret"));
    }

    #[test]
    fn lists_and_objects_are_recorded_by_size() {
        let summary = summarise(&json!({
            "document": "1",
            "start": "A1",
            "rows": [["機密", "=A1*2"], ["x"]],
            "options": {"note": "private"},
        }));
        assert_eq!(
            summary,
            json!({"document": "1", "start": "A1", "rows": {"items": 2}, "options": {"fields": 1}})
        );
        assert!(!summary.to_string().contains("機密"));
    }

    #[test]
    fn records_are_appended_to_the_file_and_kept_in_memory() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit/tools.jsonl");
        let audit = Audit::open(&path).unwrap();
        audit.record(record("read_document"));
        audit.record(record("insert_text"));
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<Value> = text
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[1]["tool"], "insert_text");
        assert_eq!(lines[1]["arguments"]["text"]["chars"], 4);
        assert!(!text.contains("你好世界"));
        assert_eq!(audit.recent().len(), 2);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }
}
