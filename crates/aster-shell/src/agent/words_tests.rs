//! The words about where text goes and who asks: a Custom provider with
//! the address it is at, the approval card's second line, and the
//! sentence for an address that is no address.

use super::*;
use aster_ai::provider::ProviderKind;
use aster_shell::i18n::Language;
use aster_shell::i18n_panel;

fn custom(url: &str) -> (AiSettings, ProviderConfig) {
    let mut settings = AiSettings::default();
    let id = settings.add_custom(ProviderKind::OpenAiCompatible, url);
    let provider = settings.provider(&id).cloned().unwrap();
    (settings, provider)
}

#[test]
fn a_custom_provider_is_named_with_the_address_text_goes_to() {
    let (_, provider) = custom("http://127.0.0.1:18434/v1");
    let zh = Language::ZhHans;
    assert_eq!(
        provider_where(&provider, zh.strings(), i18n_panel::text(zh)),
        "自定义服务（127.0.0.1:18434）"
    );
    let en = Language::En;
    assert_eq!(
        provider_where(&provider, en.strings(), i18n_panel::text(en)),
        "a custom server (127.0.0.1:18434)"
    );
    // One the person named keeps its name, with the address after it.
    let mut named = provider.clone();
    named.name = "Mein Ollama".into();
    let de = Language::De;
    assert_eq!(
        provider_where(&named, de.strings(), i18n_panel::text(de)),
        "Mein Ollama (127.0.0.1:18434)"
    );
    // A ready-made one is just its name.
    let mut ollama = ProviderConfig::from_preset("o", Preset::Custom);
    ollama.name = "Ollama".into();
    ollama.preset = Preset::OpenAi;
    assert_eq!(
        provider_where(&ollama, en.strings(), i18n_panel::text(en)),
        "Ollama"
    );
}

#[test]
fn no_language_puts_a_space_before_the_provider_in_cjk_sentences() {
    for language in [Language::ZhHans, Language::ZhHant, Language::Ja] {
        let panel = i18n_panel::text(language);
        let inline = aster_shell::i18n_inline::text(language);
        for template in [
            panel.first_use,
            panel.first_use_local,
            inline.notice_selection,
            inline.notice_nearby,
            inline.notice_cells,
            inline.local_provider,
        ] {
            assert!(!template.contains(" {provider}"), "{language:?} {template}");
            assert!(!template.contains("{provider} "), "{language:?} {template}");
        }
    }
}

#[test]
fn the_approval_card_names_the_caller_in_words_and_the_log_keeps_the_raw_name() {
    let (settings, _) = custom("http://127.0.0.1:18434/v1");
    let zh = Language::ZhHans;
    assert_eq!(
        caller_words(&settings, "ai:custom/fake-model", zh.strings()),
        "自定义 / fake-model"
    );
    assert_eq!(
        caller_words(&settings, "ai:unknown/m", zh.strings()),
        "unknown / m"
    );
    assert_eq!(
        caller_words(&settings, "mcp:Some Client", zh.strings()),
        "Some Client"
    );
    assert_eq!(
        i18n_panel::tool_title(zh, "replace_selection"),
        Some("替换选中内容")
    );
}

#[test]
fn an_address_that_is_no_address_has_a_sentence_in_every_language() {
    let error = AiError::InvalidAddress("http://localhost:127.0.0.1:18434/models".into());
    for language in Language::ALL {
        let strings = language.strings();
        let said = explain_error(&error, Some("http://localhost:127.0.0.1:18434"), strings);
        assert!(said.contains("localhost:127.0.0.1:18434"), "{said}");
        assert!(!said.contains("Not set up"), "{said}");
        assert!(!said.contains("{address}"), "{said}");
    }
    // The wording is the language's own, not the library's English.
    let zh = explain_error(&error, None, Language::ZhHans.strings());
    assert!(zh.starts_with("服务地址无效"), "{zh}");
}
