//! The assistant in everyday use: the quiet "retrying" line, the token
//! count under the input, the setting "thinking" of a Claude provider, and
//! errors and notices in the user's language with the raw message behind
//! "Details". Events are shown through `agent::feed`, as a turn's thread
//! would deliver them.

use super::*;
use aster_ai::{AgentEvent, AiError, TurnEnd};
use slint::Model;

fn isolated() -> App {
    let app = app();
    agent::isolate(&mut app.shell.borrow_mut());
    app
}

/// `(kind, text, detail)` of every row of the panel.
fn rows(app: &App) -> Vec<(i32, String, String)> {
    app.ui
        .get_ai_items()
        .iter()
        .map(|item| (item.kind, item.text.to_string(), item.detail.to_string()))
        .collect()
}

fn feed(app: &App, events: Vec<AgentEvent>) {
    agent::feed(&app.ui, &mut app.shell.borrow_mut(), events);
}

#[test]
fn a_retry_is_one_quiet_line_that_counts_up() {
    let app = isolated();
    let strings = app.shell.borrow().language.strings();
    let line = |seconds: &str, attempt: &str| {
        i18n::fill(
            &i18n::fill(strings.ai_retrying, "seconds", seconds),
            "attempt",
            attempt,
        )
    };
    feed(
        &app,
        vec![
            AgentEvent::Retrying {
                attempt: 1,
                wait_secs: 1,
                kind: "server",
            },
            AgentEvent::Retrying {
                attempt: 2,
                wait_secs: 3,
                kind: "rate_limited",
            },
        ],
    );
    // The second note rewrites the first: same request, same line.
    assert_eq!(rows(&app), vec![(4, line("3", "2"), String::new())]);
    assert!(line("3", "2").contains('3') && line("3", "2").contains('2'));
    // After the answer started, a new trouble is a new line.
    feed(
        &app,
        vec![
            AgentEvent::TextDelta("Hello".into()),
            AgentEvent::Retrying {
                attempt: 1,
                wait_secs: 2,
                kind: "server",
            },
        ],
    );
    let all = rows(&app);
    assert_eq!(all.len(), 3);
    assert_eq!(all[1].0, 1);
    assert_eq!(all[2], (4, line("2", "1"), String::new()));
}

#[test]
fn tokens_are_added_up_per_conversation_and_unknown_usage_shows_nothing() {
    let app = isolated();
    let strings = app.shell.borrow().language.strings();
    agent::refresh(&app.ui, &mut app.shell.borrow_mut());
    assert_eq!(app.ui.get_ai_usage(), "");
    feed(
        &app,
        vec![
            AgentEvent::Usage {
                input: 1000,
                output: 200,
                cached: 0,
            },
            AgentEvent::Usage {
                input: 200,
                output: 140,
                cached: 100,
            },
        ],
    );
    agent::refresh(&app.ui, &mut app.shell.borrow_mut());
    let expected = i18n::fill(
        &i18n::fill(strings.ai_usage, "input", "1.2k"),
        "output",
        "340",
    );
    assert_eq!(app.ui.get_ai_usage(), expected.as_str());
    // A new conversation starts from nothing.
    agent::new_chat(&app.ui, &mut app.shell.borrow_mut());
    assert_eq!(app.ui.get_ai_usage(), "");
}

#[test]
fn token_counts_are_short() {
    for (tokens, text) in [
        (0, "0"),
        (340, "340"),
        (999, "999"),
        (1_000, "1k"),
        (1_234, "1.2k"),
        (9_949, "9.9k"),
        (12_400, "12k"),
        (999_400, "999k"),
        (999_500, "1M"),
        (1_500_000, "1.5M"),
        (u64::MAX, "18446744073709.6M"),
    ] {
        assert_eq!(agent::compact_tokens(tokens), text, "{tokens}");
    }
}

#[test]
fn the_thinking_setting_belongs_to_a_claude_provider_and_is_kept() {
    let app = isolated();
    let ui = &app.ui;
    agent::refresh(ui, &mut app.shell.borrow_mut());
    // Claude is selected: protocol 0, thinking off.
    assert_eq!(ui.get_ai_protocol(), 0);
    assert_eq!(ui.get_ai_thinking_choice(), 0);
    ui.invoke_ai_set_thinking(2);
    assert_eq!(ui.get_ai_thinking_choice(), 2);
    {
        let shell = app.shell.borrow();
        let provider = shell.ai.as_ref().unwrap().settings.selected_provider();
        assert_eq!(
            provider.unwrap().thinking,
            aster_ai::Thinking::Medium,
            "kept with the entry"
        );
    }
    // Another entry has its own.
    ui.invoke_ai_add_provider(3);
    assert_eq!(ui.get_ai_thinking_choice(), 0);
    // Nonsense choices change nothing.
    ui.invoke_ai_set_thinking(9);
    ui.invoke_ai_set_thinking(-3);
    assert_eq!(ui.get_ai_thinking_choice(), 0);
}

fn every_error() -> Vec<AiError> {
    vec![
        AiError::Auth {
            status: 401,
            message: "invalid x-api-key".into(),
        },
        AiError::RateLimited {
            status: 429,
            message: "slow down".into(),
            retry_after: Some(3),
        },
        AiError::Server {
            status: 529,
            message: "Overloaded".into(),
            retry_after: None,
        },
        AiError::InvalidRequest {
            status: 400,
            message: "model: not found".into(),
        },
        AiError::Network("connection refused".into()),
        AiError::Reset("reset by peer".into()),
        AiError::BadResponse("an event is not JSON".into()),
        AiError::NotConfigured("no model is chosen".into()),
        AiError::TooLarge("the reply is longer than".into()),
        AiError::ContextExceeded {
            message: "maximum context length".into(),
        },
        AiError::ContextTooSmall {
            needed_tokens: 12_000,
            budget_tokens: 8_192,
        },
    ]
}

#[test]
fn every_error_kind_is_said_in_every_language() {
    for language in i18n::Language::ALL {
        let strings = language.strings();
        let mut seen = std::collections::HashSet::new();
        for error in every_error() {
            let text = agent::explain_error(&error, Some("https://api.anthropic.com"), strings);
            assert!(!text.is_empty(), "{error:?}");
            assert!(!text.contains('{'), "{language:?} {text}");
            assert!(!text.contains("HTTP"), "no raw error: {text}");
            seen.insert(text);
        }
        // Network on this computer says the server is not running.
        let down = agent::explain_error(
            &AiError::Network("refused".into()),
            Some("http://localhost:11434/v1"),
            strings,
        );
        assert!(down.contains("11434"), "{down}");
        assert!(down.contains("Ollama"), "{down}");
        // Every kind has a sentence of its own (a network error away from
        // this computer and the reset share one).
        assert_eq!(seen.len(), every_error().len() - 1, "{language:?}");
        // The cancelled turn is "stopped", and the notices are not empty.
        assert_eq!(
            agent::explain_error(&AiError::Cancelled, None, strings),
            strings.ai_stopped
        );
        for end in [TurnEnd::MaxTokens, TurnEnd::Refusal, TurnEnd::StepLimit] {
            let (text, _) = agent::end_notice(&end, strings).unwrap();
            assert!(!text.is_empty() && !text.contains('{'), "{end:?}");
        }
        assert!(agent::end_notice(&TurnEnd::Finished, strings).is_none());
        for text in [
            strings.ai_details,
            strings.ai_think_level,
            strings.ai_think_off,
            strings.ai_think_low,
            strings.ai_think_medium,
            strings.ai_think_high,
            strings.ai_think_note,
            strings.ai_usage,
            strings.ai_retrying,
        ] {
            assert!(!text.is_empty(), "{language:?}");
        }
        // The placeholders each text needs are there, in every language.
        assert!(
            strings.ai_retrying.contains("{seconds}") && strings.ai_retrying.contains("{attempt}")
        );
        assert!(strings.ai_usage.contains("{input}") && strings.ai_usage.contains("{output}"));
        assert!(strings.ai_err_invalid_request.contains("{message}"));
        assert!(strings.ai_err_server_down.contains("{address}"));
    }
}

#[test]
fn an_error_is_a_sentence_with_the_raw_message_behind_details_and_no_secrets() {
    let app = isolated();
    let strings = app.shell.borrow().language.strings();
    feed(
        &app,
        vec![
            AgentEvent::Error(AiError::Auth {
                status: 401,
                message: "invalid key sk-ant-api03-ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789".into(),
            }),
            AgentEvent::Error(AiError::RateLimited {
                status: 429,
                message: "slow".into(),
                retry_after: None,
            }),
        ],
    );
    let all = rows(&app);
    assert_eq!(all[0].0, 3);
    assert_eq!(all[0].1, strings.ai_err_auth);
    assert!(all[0].2.contains("HTTP 401"), "{:?}", all[0]);
    assert!(
        !all[0].2.contains("ABCDEFGHIJKLMNOPQRSTUVWXYZ"),
        "the key is masked: {}",
        all[0].2
    );
    assert_eq!(all[1].1, strings.ai_err_rate_limited);
    // A refused request carries the server's words in the sentence, cut
    // short, with secrets masked.
    let long = "x".repeat(900);
    feed(
        &app,
        vec![AgentEvent::Error(AiError::InvalidRequest {
            status: 400,
            message: format!("bad, key sk-ant-api03-ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 {long}"),
        })],
    );
    let last = rows(&app).pop().unwrap();
    assert!(last.1.chars().count() < 450, "{}", last.1.chars().count());
    assert!(!last.1.contains("ABCDEFGHIJKLMNOPQRSTUVWXYZ"), "{}", last.1);
}

#[test]
fn a_turn_that_ends_short_says_so_as_a_notice() {
    let app = isolated();
    let strings = app.shell.borrow().language.strings();
    feed(
        &app,
        vec![
            AgentEvent::Done {
                end: TurnEnd::MaxTokens,
            },
            AgentEvent::Done {
                end: TurnEnd::Refusal,
            },
            AgentEvent::Done {
                end: TurnEnd::StepLimit,
            },
            AgentEvent::Done {
                end: TurnEnd::Other("pause_turn".into()),
            },
            AgentEvent::Done {
                end: TurnEnd::Finished,
            },
        ],
    );
    let all = rows(&app);
    assert_eq!(all.len(), 4, "a finished turn adds nothing: {all:?}");
    assert_eq!(
        all[0],
        (4, strings.ai_notice_max_tokens.into(), String::new())
    );
    assert_eq!(all[1].1, strings.ai_notice_refusal);
    assert_eq!(all[2].1, strings.ai_notice_step_limit);
    assert_eq!(all[3], (4, strings.ai_stopped.into(), "pause_turn".into()));
    // "Continue" is something the user can say.
    assert!(
        strings.ai_notice_max_tokens.contains('“')
            || strings.ai_notice_max_tokens.contains('「')
            || strings.ai_notice_max_tokens.contains('«')
            || strings.ai_notice_max_tokens.contains("continue")
    );
}
