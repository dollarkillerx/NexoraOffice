//! What the activity page shows, apart from drawing it: the audit log read
//! back page by page with a filter on who and how a call ended, and the
//! lines of the MCP client list. The log records lengths and never content,
//! so nothing here can show content; and it holds no duration, so none is
//! shown. `ui/activity.slint` draws it and `activity_ui.rs` in the binary
//! connects the two.

use std::path::PathBuf;

use aster_mcp::McpClient;
use aster_tools::audit::{AuditEntry, Caller, Filter, Outcome, Who, read_page};
use chrono::{Local, TimeZone};

use crate::i18n::fill;
use crate::i18n_activity::ActivityText;

/// Records fetched by one "load earlier".
pub const PAGE: usize = 50;
/// Records kept on the page; beyond this the folder is the way on.
pub const MAX_KEPT: usize = 1000;
/// The longest piece of text shown from the log.
const MAX_TEXT: usize = 80;

/// One line of the list, as text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub time: String,
    pub who: String,
    pub tool: String,
    pub document: String,
    /// The position in [`Outcome::ALL`].
    pub outcome: usize,
}

/// The log as the page has read it so far.
#[derive(Debug, Default)]
pub struct ActivityView {
    path: Option<PathBuf>,
    entries: Vec<AuditEntry>,
    next: Option<u64>,
    filter: Filter,
    /// The MCP clients met in the log or connected now, in the order met.
    clients: Vec<String>,
    broken: usize,
    error: Option<String>,
}

impl ActivityView {
    pub fn new(path: Option<PathBuf>) -> Self {
        Self {
            path,
            ..Self::default()
        }
    }

    /// Read the newest records again, under the current filter.
    pub fn reload(&mut self) {
        self.entries.clear();
        self.next = None;
        self.broken = 0;
        self.error = None;
        self.fetch(None);
    }

    /// Add the records before the last ones shown.
    pub fn more(&mut self) {
        if self.has_more()
            && let Some(before) = self.next
        {
            self.fetch(Some(before));
        }
    }

    fn fetch(&mut self, before: Option<u64>) {
        let Some(path) = &self.path else {
            return;
        };
        let room = MAX_KEPT.saturating_sub(self.entries.len()).min(PAGE);
        match read_page(path, before, room, &self.filter) {
            Ok(page) => {
                self.entries.extend(page.entries);
                self.next = page.next;
                self.broken += page.broken;
                for name in page.clients {
                    self.know_client(&name);
                }
            }
            Err(error) => {
                self.error = Some(error.to_string());
                self.next = None;
            }
        }
    }

    fn know_client(&mut self, name: &str) {
        if !self.clients.iter().any(|known| known == name) {
            self.clients.push(name.to_owned());
        }
    }

    /// Clients connected now can be chosen even before the log names them.
    pub fn know_clients<'a>(&mut self, names: impl IntoIterator<Item = &'a str>) {
        for name in names {
            self.know_client(name);
        }
    }

    pub fn has_more(&self) -> bool {
        self.next.is_some() && self.entries.len() < MAX_KEPT
    }

    /// The records are as many as the page keeps and the file goes on.
    pub fn at_limit(&self) -> bool {
        self.next.is_some() && self.entries.len() >= MAX_KEPT
    }

    pub fn has_log(&self) -> bool {
        self.path.as_ref().is_some_and(|path| path.is_file())
    }

    pub fn path(&self) -> Option<&PathBuf> {
        self.path.as_ref()
    }

    /// The choices of the "who" filter: everyone, the assistant, then each
    /// MCP client known.
    pub fn who_choices(&self) -> Vec<Who> {
        let mut choices = vec![Who::Everyone, Who::Assistant];
        choices.extend(self.clients.iter().cloned().map(Who::Client));
        choices
    }

    pub fn who_names(&self, text: &ActivityText) -> Vec<String> {
        self.who_choices()
            .into_iter()
            .map(|who| match who {
                Who::Everyone => text.who_all.to_owned(),
                Who::Assistant => text.who_assistant.to_owned(),
                Who::Client(name) => format!("MCP · {name}"),
            })
            .collect()
    }

    pub fn who_index(&self) -> usize {
        self.who_choices()
            .iter()
            .position(|who| *who == self.filter.who)
            .unwrap_or(0)
    }

    /// Choose by position in [`Self::who_choices`], and read again.
    pub fn set_who(&mut self, index: usize) {
        if let Some(who) = self.who_choices().into_iter().nth(index) {
            self.filter.who = who;
            self.reload();
        }
    }

    /// The choices of the outcome filter: all, then [`Outcome::ALL`].
    pub fn outcome_names(text: &ActivityText) -> Vec<String> {
        [
            text.outcome_all,
            text.out_allowed,
            text.out_approved,
            text.out_denied,
            text.out_hidden,
            text.out_failed,
            text.out_cancelled,
        ]
        .map(str::to_owned)
        .to_vec()
    }

    pub fn outcome_index(&self) -> usize {
        self.filter
            .outcome
            .and_then(|outcome| Outcome::ALL.iter().position(|o| *o == outcome))
            .map_or(0, |at| at + 1)
    }

    /// Choose by position in [`Self::outcome_names`], and read again.
    pub fn set_outcome(&mut self, index: usize) {
        self.filter.outcome = index
            .checked_sub(1)
            .and_then(|at| Outcome::ALL.get(at).copied());
        self.reload();
    }

    pub fn rows(&self) -> Vec<Row> {
        self.entries
            .iter()
            .map(|entry| Row {
                time: format_time(entry.time),
                who: who_text(&entry.caller),
                tool: clean(&entry.tool),
                document: entry.document.as_deref().map(clean).unwrap_or_default(),
                outcome: Outcome::ALL
                    .iter()
                    .position(|o| *o == entry.outcome)
                    .unwrap_or(0),
            })
            .collect()
    }

    /// What to say under the list: why it is empty, what was skipped.
    pub fn note(&self, text: &ActivityText) -> String {
        let mut lines = Vec::new();
        if let Some(error) = &self.error {
            lines.push(fill(text.read_failed, "error", error));
        } else if !self.has_log() {
            lines.push(text.no_log.to_owned());
        } else if self.entries.is_empty() {
            lines.push(text.empty.to_owned());
        }
        if self.broken > 0 {
            lines.push(fill(text.broken, "count", &self.broken.to_string()));
        }
        if self.at_limit() {
            lines.push(fill(
                text.limit_reached,
                "count",
                &self.entries.len().to_string(),
            ));
        }
        lines.join("\n")
    }
}

/// A piece of text from the log as the page shows it: no control
/// characters, at most [`MAX_TEXT`] characters. A tool name that is not a
/// tool is whatever a client sent.
fn clean(text: &str) -> String {
    let mut shown: String = text
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_TEXT + 1)
        .collect();
    if shown.chars().count() > MAX_TEXT {
        shown = shown.chars().take(MAX_TEXT).collect();
        shown.push('…');
    }
    shown
}

fn who_text(caller: &Caller) -> String {
    match caller {
        Caller::Assistant { provider, model } if model.is_empty() => clean(provider),
        Caller::Assistant { provider, model } => format!("{} / {}", clean(provider), clean(model)),
        Caller::Mcp(name) => format!("MCP · {}", clean(name)),
        Caller::Other(text) => clean(text),
    }
}

/// A time in milliseconds since the Unix epoch, in the user's time zone.
pub fn format_time(millis: u64) -> String {
    i64::try_from(millis)
        .ok()
        .and_then(|millis| Local.timestamp_millis_opt(millis).single())
        .map_or_else(
            || "—".to_owned(),
            |time| time.format("%Y-%m-%d %H:%M:%S").to_string(),
        )
}

/// One connected MCP client as the page lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientRow {
    /// The name and version the client sent.
    pub title: String,
    /// How it is connected and since when.
    pub connection: String,
    /// The last call, the number of calls and those running now.
    pub activity: String,
}

pub fn client_rows(text: &ActivityText, clients: &[McpClient]) -> Vec<ClientRow> {
    clients
        .iter()
        .map(|client| {
            let title = if client.version.is_empty() {
                client.name.clone()
            } else {
                format!("{} {}", client.name, client.version)
            };
            let connection = format!(
                "{} · {}",
                text.client_stdio,
                fill(text.client_since, "time", &format_time(client.connected_at))
            );
            let last = client.last_call.map_or_else(
                || text.client_never.to_owned(),
                |at| fill(text.client_last, "time", &format_time(at)),
            );
            let mut activity = format!(
                "{last} · {}",
                fill(text.client_calls, "count", &client.calls.to_string())
            );
            if client.running > 0 {
                activity.push_str(" · ");
                activity.push_str(&fill(
                    text.client_running,
                    "count",
                    &client.running.to_string(),
                ));
            }
            ClientRow {
                title,
                connection,
                activity,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n_activity::EN;
    use serde_json::json;

    fn line(time: u64, caller: &str, tool: &str, verdict: &str, ok: bool) -> String {
        json!({"time": time, "caller": caller, "tool": tool, "document": "a.md",
               "verdict": verdict, "approval": null, "ok": ok, "error": null, "arguments": {}})
        .to_string()
    }

    fn view(lines: &[String]) -> (tempfile::TempDir, ActivityView) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tools.jsonl");
        std::fs::write(&path, lines.join("\n") + "\n").unwrap();
        let mut view = ActivityView::new(Some(path));
        view.reload();
        (dir, view)
    }

    #[test]
    fn newest_first_and_paged_by_the_page_size() {
        let lines: Vec<String> = (1..=120)
            .map(|time| line(time, "ai:ollama/llama3", "read_document", "allow", true))
            .collect();
        let (_dir, mut view) = view(&lines);
        assert_eq!(view.rows().len(), PAGE);
        assert_eq!(view.rows()[0].who, "ollama / llama3");
        assert!(view.has_more());
        view.more();
        view.more();
        assert_eq!(view.rows().len(), 120);
        assert!(!view.has_more());
        assert_eq!(view.note(&EN), "");
        let times: Vec<_> = view.entries.iter().map(|e| e.time).collect();
        assert!(times.windows(2).all(|pair| pair[0] > pair[1]));
    }

    #[test]
    fn the_page_stops_at_its_limit_and_says_so() {
        let lines: Vec<String> = (1..=(MAX_KEPT as u64 + 30))
            .map(|time| line(time, "ai:p/m", "read_document", "allow", true))
            .collect();
        let (_dir, mut view) = view(&lines);
        for _ in 0..30 {
            view.more();
        }
        assert_eq!(view.rows().len(), MAX_KEPT);
        assert!(!view.has_more());
        assert!(view.at_limit());
        assert!(view.note(&EN).contains("1000"));
    }

    #[test]
    fn filters_read_again_and_clients_are_offered() {
        let lines = vec![
            line(1, "mcp:Cursor", "read_document", "allow", true),
            line(2, "ai:p/m", "insert_text", "hidden", false),
            line(3, "mcp:Zed", "insert_text", "deny", false),
            line(4, "mcp:Cursor", "insert_text", "allow", false),
        ];
        let (_dir, mut view) = view(&lines);
        assert_eq!(view.rows().len(), 4);
        assert_eq!(
            view.who_names(&EN),
            ["All", "Built-in assistant", "MCP · Cursor", "MCP · Zed"]
        );
        view.set_who(2);
        assert_eq!(view.who_index(), 2);
        assert_eq!(view.rows().len(), 2);
        view.set_outcome(
            Outcome::ALL
                .iter()
                .position(|o| *o == Outcome::Failed)
                .unwrap()
                + 1,
        );
        assert_eq!(view.rows().len(), 1);
        assert_eq!(view.rows()[0].time.len(), "2024-01-01 00:00:00".len());
        assert_eq!(view.outcome_index(), 5);
        view.set_who(0);
        view.set_outcome(0);
        assert_eq!(view.rows().len(), 4);
        view.know_clients(["Claude Code", "Zed"]);
        assert_eq!(view.who_names(&EN).len(), 5);
        // An index out of range changes nothing.
        view.set_who(99);
        assert_eq!(view.who_index(), 0);
    }

    #[test]
    fn broken_lines_a_missing_file_and_an_empty_result_are_explained() {
        let lines = vec![
            "garbage".to_owned(),
            line(1, "ai:p/m", "read_document", "allow", true),
        ];
        let (dir, mut view) = view(&lines);
        assert_eq!(view.rows().len(), 1);
        assert_eq!(
            view.note(&EN),
            "1 lines could not be read and were skipped."
        );
        view.set_who(1);
        view.set_outcome(2);
        assert!(view.note(&EN).starts_with("No records match."));
        let mut missing = ActivityView::new(Some(dir.path().join("none.jsonl")));
        missing.reload();
        assert!(missing.note(&EN).starts_with("Could not read"));
        let mut none = ActivityView::new(None);
        none.reload();
        assert_eq!(none.note(&EN), EN.no_log);
        assert!(none.rows().is_empty());
    }

    #[test]
    fn text_from_the_log_is_cleaned_for_display() {
        let long = "t".repeat(200);
        let lines = vec![line(
            1,
            "mcp:x",
            &format!("bad\u{7}\n{long}"),
            "invalid",
            false,
        )];
        let (_dir, view) = view(&lines);
        let row = &view.rows()[0];
        assert!(row.tool.starts_with("badt"));
        assert_eq!(row.tool.chars().count(), MAX_TEXT + 1);
        assert!(row.tool.ends_with('…'));
        assert_eq!(row.who, "MCP · x");
        assert_eq!(row.document, "a.md");
    }

    #[test]
    fn client_rows_show_what_the_server_counts() {
        let client = McpClient {
            connection: 1,
            name: "Claude Code".to_owned(),
            version: "2.0.1".to_owned(),
            protocol_version: "2025-06-18".to_owned(),
            connected_at: 1_700_000_000_000,
            last_call: Some(1_700_000_060_000),
            calls: 12,
            running: 2,
        };
        let idle = McpClient {
            name: "Zed".to_owned(),
            version: String::new(),
            last_call: None,
            calls: 0,
            running: 0,
            ..client.clone()
        };
        let rows = client_rows(&EN, &[client, idle]);
        assert_eq!(rows[0].title, "Claude Code 2.0.1");
        assert!(
            rows[0]
                .connection
                .starts_with("Connected through the stdio bridge (aster-mcp) · Connected 20")
        );
        assert!(rows[0].activity.starts_with("Last call 20"));
        assert!(
            rows[0]
                .activity
                .ends_with("12 calls in all · 2 running now")
        );
        assert_eq!(rows[1].title, "Zed");
        assert_eq!(rows[1].activity, "No calls yet · 0 calls in all");
    }
}
