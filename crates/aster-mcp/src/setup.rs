//! What the settings page shows for connecting a client: the command that
//! adds Aster Office to Claude Code, and the configuration blocks that
//! Claude Desktop, Cursor and Codex read. All of them start the stdio
//! bridge, `aster-mcp`, which ships next to the application's own
//! executable.
//!
//! Formats, as the clients' public documentation gives them: Claude
//! Desktop reads `mcpServers` in `claude_desktop_config.json`; Claude Code
//! takes `claude mcp add <name> -- <command>`; Cursor reads `mcpServers`
//! in `~/.cursor/mcp.json`; Codex reads `[mcp_servers.<name>]` tables in
//! `~/.codex/config.toml` (or `codex mcp add <name> -- <command>`).

use std::path::{Path, PathBuf};

use serde_json::json;

/// The name clients list the server under.
pub const SERVER_NAME: &str = "aster-office";

/// The bridge's file name on this system.
pub const BRIDGE_NAME: &str = if cfg!(windows) {
    "aster-mcp.exe"
} else {
    "aster-mcp"
};

/// Ready-to-copy client setup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientSetup {
    /// `claude mcp add aster-office -- <bridge>`, quoted for the shell.
    pub claude_code: String,
    /// `{"mcpServers": {"aster-office": {"command": "<bridge>"}}}`, pretty
    /// printed.
    pub json_config: String,
}

/// The clients the page has a snippet for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnippetClient {
    ClaudeDesktop,
    ClaudeCode,
    Cursor,
    Codex,
}

/// What a snippet is written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnippetFormat {
    Command,
    Json,
    Toml,
}

/// One ready-to-copy snippet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snippet {
    pub client: SnippetClient,
    pub format: SnippetFormat,
    /// The file the text goes into, as the client's documentation names
    /// it; empty for a command.
    pub file: &'static str,
    pub text: String,
}

/// Every snippet for a bridge at `bridge`, in the order the page lists them.
pub fn snippets(bridge: &Path) -> Vec<Snippet> {
    let path = bridge.display().to_string();
    let pretty =
        |value: serde_json::Value| serde_json::to_string_pretty(&value).unwrap_or_default();
    let desktop = pretty(json!({ "mcpServers": { SERVER_NAME: { "command": path } } }));
    let cursor = pretty(json!({ "mcpServers": { SERVER_NAME: { "command": path, "args": [] } } }));
    let codex_table = format!(
        "[mcp_servers.{SERVER_NAME}]\ncommand = {}\nargs = []\n",
        toml_string(&path)
    );
    vec![
        Snippet {
            client: SnippetClient::ClaudeDesktop,
            format: SnippetFormat::Json,
            file: if cfg!(windows) {
                "%APPDATA%\\Claude\\claude_desktop_config.json"
            } else if cfg!(target_os = "macos") {
                "~/Library/Application Support/Claude/claude_desktop_config.json"
            } else {
                "~/.config/Claude/claude_desktop_config.json"
            },
            text: desktop,
        },
        Snippet {
            client: SnippetClient::ClaudeCode,
            format: SnippetFormat::Command,
            file: "",
            text: format!("claude mcp add {SERVER_NAME} -- {}", shell_quote(&path)),
        },
        Snippet {
            client: SnippetClient::Cursor,
            format: SnippetFormat::Json,
            file: "~/.cursor/mcp.json",
            text: cursor,
        },
        Snippet {
            client: SnippetClient::Codex,
            format: SnippetFormat::Toml,
            file: "~/.codex/config.toml",
            text: codex_table,
        },
        Snippet {
            client: SnippetClient::Codex,
            format: SnippetFormat::Command,
            file: "",
            text: format!("codex mcp add {SERVER_NAME} -- {}", shell_quote(&path)),
        },
    ]
}

/// A TOML string for `text`: a literal string (nothing to escape, which
/// suits Windows paths) unless it holds a quote or a control character,
/// then a basic string with the escapes TOML defines.
fn toml_string(text: &str) -> String {
    if !text.contains('\'') && !text.chars().any(char::is_control) {
        return format!("'{text}'");
    }
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The setup snippets for a bridge at `bridge`.
pub fn client_setup(bridge: &Path) -> ClientSetup {
    let path = bridge.display().to_string();
    let config = json!({ "mcpServers": { SERVER_NAME: { "command": path } } });
    ClientSetup {
        claude_code: format!("claude mcp add {SERVER_NAME} -- {}", shell_quote(&path)),
        json_config: serde_json::to_string_pretty(&config).unwrap_or_default(),
    }
}

/// Where the bridge is: next to the running executable. `None` if the
/// executable's own path is unknown.
pub fn bridge_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    Some(exe.parent()?.join(BRIDGE_NAME))
}

/// Quote a path for the user's shell when it needs it. On macOS the bridge
/// usually sits inside `Aster Office.app`, so the space alone makes this
/// necessary.
fn shell_quote(text: &str) -> String {
    let plain = text.chars().all(|c| {
        c.is_ascii_alphanumeric() || "/._-+:@%,=".contains(c) || (cfg!(windows) && c == '\\')
    });
    if plain && !text.is_empty() {
        return text.to_owned();
    }
    if cfg!(windows) {
        // cmd and PowerShell both take double quotes; Windows paths cannot
        // contain them.
        format!("\"{text}\"")
    } else {
        format!("'{}'", text.replace('\'', "'\\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(unix)]
    fn the_snippets_quote_the_path() {
        let setup = client_setup(Path::new(
            "/Applications/Aster Office.app/Contents/MacOS/aster-mcp",
        ));
        assert_eq!(
            setup.claude_code,
            "claude mcp add aster-office -- '/Applications/Aster Office.app/Contents/MacOS/aster-mcp'"
        );
        let config: serde_json::Value = serde_json::from_str(&setup.json_config).unwrap();
        assert_eq!(
            config["mcpServers"]["aster-office"]["command"],
            "/Applications/Aster Office.app/Contents/MacOS/aster-mcp"
        );
        let plain = client_setup(Path::new("/usr/bin/aster-mcp"));
        assert_eq!(
            plain.claude_code,
            "claude mcp add aster-office -- /usr/bin/aster-mcp"
        );
        assert_eq!(shell_quote("/it's"), "'/it'\\''s'");
    }

    /// The `key = value` lines of a TOML table, for the strings and the
    /// empty array these snippets use.
    fn toml_values(text: &str) -> (String, Vec<(String, String)>) {
        let mut lines = text.lines();
        let header = lines.next().unwrap().to_owned();
        let pairs = lines
            .map(|line| {
                let (key, value) = line.split_once(" = ").unwrap();
                let value = if let Some(inner) = value.strip_prefix('\'') {
                    inner.strip_suffix('\'').unwrap().to_owned()
                } else if let Some(inner) = value.strip_prefix('"') {
                    let mut out = String::new();
                    let mut chars = inner.strip_suffix('"').unwrap().chars();
                    while let Some(c) = chars.next() {
                        if c != '\\' {
                            out.push(c);
                            continue;
                        }
                        match chars.next().unwrap() {
                            'n' => out.push('\n'),
                            't' => out.push('\t'),
                            'u' => {
                                let code: String = chars.by_ref().take(4).collect();
                                let code = u32::from_str_radix(&code, 16).unwrap();
                                out.push(char::from_u32(code).unwrap());
                            }
                            other => out.push(other),
                        }
                    }
                    out
                } else {
                    value.to_owned()
                };
                (key.to_owned(), value)
            })
            .collect();
        (header, pairs)
    }

    #[test]
    fn every_snippet_names_the_bridge_and_is_valid() {
        for bridge in [
            "/Applications/Aster Office.app/Contents/MacOS/aster-mcp",
            "/it's/a \"path\"/aster-mcp",
            "C:\\Program Files\\Aster Office\\aster-mcp.exe",
        ] {
            let all = snippets(Path::new(bridge));
            let clients: Vec<_> = all.iter().map(|snippet| snippet.client).collect();
            assert_eq!(
                clients,
                [
                    SnippetClient::ClaudeDesktop,
                    SnippetClient::ClaudeCode,
                    SnippetClient::Cursor,
                    SnippetClient::Codex,
                    SnippetClient::Codex
                ]
            );
            for snippet in &all {
                match snippet.format {
                    SnippetFormat::Json => {
                        let value: serde_json::Value = serde_json::from_str(&snippet.text).unwrap();
                        assert_eq!(value["mcpServers"]["aster-office"]["command"], bridge);
                        assert!(snippet.file.ends_with(".json"));
                    }
                    SnippetFormat::Toml => {
                        let (header, pairs) = toml_values(&snippet.text);
                        assert_eq!(header, "[mcp_servers.aster-office]");
                        assert_eq!(pairs[0], ("command".to_owned(), bridge.to_owned()));
                        assert_eq!(pairs[1], ("args".to_owned(), "[]".to_owned()));
                        assert_eq!(snippet.file, "~/.codex/config.toml");
                    }
                    SnippetFormat::Command => {
                        assert!(snippet.text.contains("aster-office -- "));
                        assert!(snippet.text.contains("aster-mcp"));
                    }
                }
            }
        }
    }

    #[test]
    fn toml_strings_escape_what_needs_it() {
        assert_eq!(toml_string("/a b/c"), "'/a b/c'");
        assert_eq!(toml_string("C:\\x"), "'C:\\x'");
        assert_eq!(toml_string("it's"), "\"it's\"");
        assert_eq!(toml_string("a\"b\\c'"), "\"a\\\"b\\\\c'\"");
        assert_eq!(toml_string("a\nb"), "\"a\\nb\"");
    }

    #[test]
    fn the_bridge_is_next_to_the_executable() {
        let path = bridge_path().unwrap();
        assert!(path.ends_with(BRIDGE_NAME));
    }
}
