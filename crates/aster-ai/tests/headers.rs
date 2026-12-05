//! Extra request headers and the header of the API key, against a mock
//! provider on 127.0.0.1: they are sent to the provider's own address and
//! nowhere else, and what is not a good header is never sent.

mod common;

use std::sync::atomic::AtomicBool;

use aster_ai::{
    AgentOptions, AiError, ContextBudget, ExtraHeader, KeyStore, MemoryKeyStore, Message, Preset,
    Provider, ProviderConfig, TurnContext, TurnEnd, connect, run, tool_defs, user_message,
    with_header_values,
};
use aster_tools::ToolResult;
use common::{Block, MockServer, Reply, anthropic, openai};
use serde_json::Value;

fn gateway(server: &MockServer, headers: &[(&str, &str)]) -> ProviderConfig {
    let mut config = ProviderConfig::from_preset("gateway", Preset::Custom);
    config.base_url = format!("{}/v1", server.base);
    config.model = "test-model".into();
    config.context = ContextBudget::Tokens(131_072);
    config.extra_headers = headers
        .iter()
        .map(|(name, value)| ExtraHeader::new(*name, *value))
        .collect();
    config
}

fn nothing(_: &str, _: &Value) -> ToolResult {
    ToolResult {
        text: "[]".into(),
        is_error: false,
    }
}

fn ask(provider: &dyn Provider) -> Result<TurnEnd, AiError> {
    let mut conversation: Vec<Message> = vec![user_message("hi", &TurnContext::default())];
    run(
        provider,
        &mut conversation,
        &tool_defs(aster_tools::tools()),
        &nothing,
        &AgentOptions::default(),
        &mut |_| {},
        &AtomicBool::new(false),
    )
}

fn answer() -> Reply {
    Reply::stream(openai(&[Block::Text("ok".into())], "stop"))
}

#[test]
fn extra_headers_go_with_every_request_to_the_providers_own_address() {
    let server = MockServer::start(vec![answer()]);
    let config = gateway(&server, &[("X-Gateway-Team", "blue"), ("x-trace", "a b")]);
    let provider = connect(config, Some("secret-key".into()));
    assert!(ask(&*provider).is_ok());
    let sent = server.requests();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].header("x-gateway-team"), Some("blue"));
    assert_eq!(sent[0].header("x-trace"), Some("a b"));
    // The key is still sent as the protocol says.
    assert_eq!(sent[0].header("authorization"), Some("Bearer secret-key"));
}

#[test]
fn the_key_can_go_in_a_header_of_its_own() {
    let server = MockServer::start(vec![answer()]);
    let mut config = gateway(&server, &[]);
    config.key_header = Some("api-key".into());
    let provider = connect(config, Some("secret-key".into()));
    assert!(ask(&*provider).is_ok());
    let sent = &server.requests()[0];
    assert_eq!(sent.header("api-key"), Some("secret-key"));
    assert_eq!(sent.header("authorization"), None);
}

#[test]
fn the_anthropic_protocol_keeps_its_own_key_header() {
    let server = MockServer::start(vec![Reply::stream(anthropic(
        &[Block::Text("ok".into())],
        "end_turn",
    ))]);
    let mut config = ProviderConfig::from_preset("claude-gw", Preset::Anthropic);
    config.base_url = server.base.clone();
    config.context = ContextBudget::Tokens(131_072);
    config.key_header = Some("api-key".into());
    config.extra_headers = vec![ExtraHeader::new("x-team", "blue")];
    let provider = connect(config, Some("secret-key".into()));
    let result = ask(&*provider);
    assert!(result.is_ok(), "{result:?}");
    let sent = &server.requests()[0];
    assert_eq!(sent.header("x-api-key"), Some("secret-key"));
    assert_eq!(sent.header("api-key"), None);
    assert_eq!(sent.header("x-team"), Some("blue"));
}

#[test]
fn a_redirect_does_not_carry_the_headers_to_another_origin() {
    let elsewhere = MockServer::start(vec![answer()]);
    let server = MockServer::start(vec![Reply::Redirect {
        location: format!("{}/v1/chat/completions", elsewhere.base),
    }]);
    let provider = connect(
        gateway(&server, &[("x-gateway-team", "blue")]),
        Some("secret-key".into()),
    );
    assert!(ask(&*provider).is_err());
    assert_eq!(server.requests().len(), 1);
    assert!(elsewhere.requests().is_empty());
}

#[test]
fn headers_saved_for_one_address_are_not_sent_to_another() {
    let server = MockServer::start(vec![answer()]);
    let mut config = gateway(&server, &[("x-gateway-team", "blue")]);
    // They were saved for another address; no key is involved.
    config.key_host = Some("https://gateway.example.com:443".into());
    let provider = connect(config, None);
    let result = ask(&*provider);
    assert!(
        matches!(result, Err(AiError::NotConfigured(_))),
        "{result:?}"
    );
    assert!(server.requests().is_empty());
}

#[test]
fn a_header_that_is_not_valid_stops_the_request_before_it_goes_out() {
    for (name, value) in [
        ("Host", "evil.example.com"),
        ("Content-Length", "5"),
        ("Transfer-Encoding", "chunked"),
        ("x-team", "blue\r\nx-injected: yes"),
        ("x team", "blue"),
        ("x-team", ""),
    ] {
        let server = MockServer::start(vec![answer()]);
        let provider = connect(gateway(&server, &[(name, value)]), None);
        let result = ask(&*provider);
        assert!(
            matches!(result, Err(AiError::NotConfigured(_))),
            "{name}: {result:?}"
        );
        assert!(server.requests().is_empty(), "{name}");
    }
}

#[test]
fn the_values_come_from_the_key_store_and_the_settings_hold_names_only() {
    let keys = MemoryKeyStore::default();
    let server = MockServer::start(vec![answer()]);
    let mut config = gateway(&server, &[("x-gateway-team", "blue"), ("x-other", "green")]);
    aster_ai::save_header_values(&keys, "gateway", &config.extra_headers).unwrap();
    // As the settings file gives them back: names without values.
    for header in &mut config.extra_headers {
        header.value.clear();
    }
    // One value was lost: that header is left out, not sent empty.
    keys.set(
        &aster_ai::header_values_id("gateway"),
        r#"{"x-gateway-team":"blue"}"#,
    )
    .unwrap();
    let filled = with_header_values(&config, &keys);
    assert_eq!(
        filled.extra_headers,
        vec![ExtraHeader::new("x-gateway-team", "blue")]
    );
    let provider = connect(filled, None);
    assert!(ask(&*provider).is_ok());
    let sent = &server.requests()[0];
    assert_eq!(sent.header("x-gateway-team"), Some("blue"));
    assert_eq!(sent.header("x-other"), None);
    // A debug print of the settings never shows a value.
    assert!(!format!("{config:?}").contains("blue"));
    assert!(!format!("{:?}", ExtraHeader::new("a", "hunter22")).contains("hunter22"));
}
