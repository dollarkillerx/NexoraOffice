//! The assistant's settings and its API keys. The settings (providers,
//! which one is selected, redaction, the step limit) are a JSON file at a
//! path the shell chooses; reading is forgiving, so a field that is missing,
//! of the wrong type or unknown falls back to its default instead of losing
//! the rest. API keys are never in that file: they live in the system key
//! store (Keychain, Credential Manager, the Secret Service or keyutils)
//! behind the [`KeyStore`] trait, under the service `Aster Office` and the
//! account `ai.provider.<id>.key`.
//!
//! Each stored item is read from the system store at most once per run, by
//! wrapping it in [`CachedKeyStore`]. Reading is what makes the system ask
//! ("<app> wants to use confidential information stored in ..."): a build
//! the system does not know yet (every ad hoc signed test build, and every
//! new version) is asked about once per read, and a person who answers
//! "Allow" instead of "Always Allow" would otherwise be asked on every
//! request. A key found once is kept in memory until the app quits, so a key
//! changed or deleted by another program (or another running copy) in the
//! meantime is seen only after a restart. A lookup that finds nothing is not
//! kept, and neither is an error (the person pressed "Deny", the store was
//! locked): the next call asks again.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs;
use std::io;
use std::path::Path;
use std::sync::Mutex;

use serde_json::{Map, Value, json};

use crate::agent::{AgentOptions, DEFAULT_MAX_STEPS};
use crate::provider::{
    Capabilities, ContextBudget, ExtraHeader, MAX_EXTRA_HEADERS, Preset, ProviderConfig,
    ProviderKind, Thinking, check_header, check_header_name,
};

/// The most steps the settings allow per turn.
pub const MAX_STEPS_LIMIT: usize = 100;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiSettings {
    pub providers: Vec<ProviderConfig>,
    /// The id of the provider in use, one of `providers`.
    pub selected: Option<String>,
    /// Mask likely secrets before sending; on unless the user turns it off.
    pub redact: bool,
    /// Model requests per user turn.
    pub max_steps: usize,
}

impl Default for AiSettings {
    /// One entry for each ready-made provider, Anthropic selected.
    fn default() -> Self {
        let providers: Vec<ProviderConfig> = [Preset::Anthropic, Preset::OpenAi, Preset::DeepSeek]
            .into_iter()
            .map(|preset| ProviderConfig::from_preset(preset.key(), preset))
            .collect();
        Self {
            selected: providers.first().map(|provider| provider.id.clone()),
            providers,
            redact: true,
            max_steps: DEFAULT_MAX_STEPS,
        }
    }
}

impl AiSettings {
    /// The settings in `path`, or the defaults when the file is missing or
    /// not JSON.
    pub fn load(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .map(|value| Self::from_json(&value))
            .unwrap_or_default()
    }

    /// Write the settings to `path`, through a temporary file so a crash
    /// never leaves half a file.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let mut text = serde_json::to_string_pretty(&self.to_json()).map_err(io::Error::other)?;
        text.push('\n');
        let mut temporary = path.as_os_str().to_owned();
        temporary.push(".tmp");
        fs::write(&temporary, text)?;
        fs::rename(&temporary, path)
    }

    pub fn to_json(&self) -> Value {
        let providers: Vec<Value> = self
            .providers
            .iter()
            .map(|provider| {
                json!({
                    "id": provider.id,
                    "kind": provider.kind.key(),
                    "preset": provider.preset.key(),
                    "name": provider.name,
                    "base_url": provider.base_url,
                    "model": provider.model,
                    "allow_insecure": provider.allow_insecure,
                    "key_host": provider.key_host,
                    "capabilities": {
                        "tools": provider.capabilities.tools,
                        "streaming": provider.capabilities.streaming,
                    },
                    "verified": provider.verified,
                    "max_output_tokens": provider.max_output_tokens,
                    "context_tokens": match provider.context {
                        ContextBudget::Auto => Value::Null,
                        ContextBudget::Tokens(tokens) => json!(tokens),
                    },
                    "thinking": provider.thinking.key(),
                    // Names only: the values are secrets, kept in the key
                    // store (see `save_header_values`).
                    "extra_header_names": provider
                        .extra_headers
                        .iter()
                        .map(|header| header.name.as_str())
                        .collect::<Vec<_>>(),
                    "key_header": provider.key_header,
                })
            })
            .collect();
        json!({
            "providers": providers,
            "selected": self.selected,
            "redact": self.redact,
            "max_steps": self.max_steps,
        })
    }

    pub fn from_json(value: &Value) -> Self {
        let defaults = Self::default();
        let providers = match value.get("providers").and_then(Value::as_array) {
            Some(list) => {
                let mut seen = HashSet::new();
                list.iter()
                    .filter_map(|entry| entry.as_object().and_then(provider_from))
                    .filter(|provider| seen.insert(provider.id.clone()))
                    .collect()
            }
            None => defaults.providers,
        };
        let selected = value
            .get("selected")
            .and_then(Value::as_str)
            .filter(|id| providers.iter().any(|provider| provider.id == *id))
            .map(str::to_string)
            .or_else(|| providers.first().map(|provider| provider.id.clone()));
        let max_steps = value
            .get("max_steps")
            .and_then(Value::as_u64)
            .map_or(DEFAULT_MAX_STEPS, |steps| {
                (steps as usize).clamp(1, MAX_STEPS_LIMIT)
            });
        Self {
            providers,
            selected,
            redact: value
                .get("redact")
                .and_then(Value::as_bool)
                .unwrap_or(defaults.redact),
            max_steps,
        }
    }

    /// Make sure there is an entry for each ready-made provider (a file
    /// written by hand, or by an older version, may lack some); they go at
    /// the end. Something is selected afterwards.
    pub fn ensure_presets(&mut self) {
        for preset in [Preset::Anthropic, Preset::OpenAi, Preset::DeepSeek] {
            if !self.providers.iter().any(|p| p.preset == preset) {
                let id = if self.provider(preset.key()).is_none() {
                    preset.key().to_string()
                } else {
                    format!("{}-preset", preset.key())
                };
                self.providers.push(ProviderConfig::from_preset(id, preset));
            }
        }
        if self.selected_provider().is_none() {
            self.selected = self.providers.first().map(|p| p.id.clone());
        }
    }

    /// Add an entry for a server of the user's own (the "Custom" preset,
    /// which speaks `kind`) and give back its id. Several can exist side by
    /// side, say Ollama and LM Studio; the id and the name are made unique.
    pub fn add_custom(&mut self, kind: ProviderKind, base_url: &str) -> String {
        let mut number = 1;
        let id = loop {
            let id = if number == 1 {
                "custom".to_string()
            } else {
                format!("custom-{number}")
            };
            if self.provider(&id).is_none() {
                break id;
            }
            number += 1;
        };
        let mut config = ProviderConfig::custom(id.clone(), kind, base_url);
        if number > 1 {
            config.name = format!("{} {number}", config.name);
        }
        self.providers.push(config);
        id
    }

    /// Remove an entry. The one in use moves to the first that is left.
    /// Returns whether there was one. The caller deletes its API key.
    pub fn remove_provider(&mut self, id: &str) -> bool {
        let before = self.providers.len();
        self.providers.retain(|provider| provider.id != id);
        if self.selected.as_deref() == Some(id) {
            self.selected = self.providers.first().map(|provider| provider.id.clone());
        }
        self.providers.len() != before
    }

    pub fn provider(&self, id: &str) -> Option<&ProviderConfig> {
        self.providers.iter().find(|provider| provider.id == id)
    }

    pub fn selected_provider(&self) -> Option<&ProviderConfig> {
        self.selected.as_deref().and_then(|id| self.provider(id))
    }

    /// The loop options these settings ask for.
    pub fn agent_options(&self) -> AgentOptions {
        AgentOptions {
            max_steps: self.max_steps,
            redact: self.redact,
            ..AgentOptions::default()
        }
    }
}

/// One provider entry; `None` when it has no usable id. The other fields
/// fall back to the preset's defaults.
fn provider_from(entry: &Map<String, Value>) -> Option<ProviderConfig> {
    let text = |field: &str| entry.get(field).and_then(Value::as_str);
    let id = text("id").map(str::trim).filter(|id| !id.is_empty())?;
    let kind = text("kind").and_then(ProviderKind::from_key);
    let preset = text("preset")
        .and_then(Preset::from_key)
        // A Custom entry speaks either format; the others one.
        .filter(|preset| *preset == Preset::Custom || kind.is_none_or(|kind| preset.kind() == kind))
        .unwrap_or(match kind {
            Some(ProviderKind::Anthropic) => Preset::Anthropic,
            _ => Preset::Custom,
        });
    let mut provider = ProviderConfig::from_preset(id, preset);
    if preset == Preset::Custom
        && let Some(kind) = kind
    {
        provider.kind = kind;
    }
    let flag = |object: &str, field: &str| {
        entry
            .get(object)
            .and_then(|value| value.get(field))
            .and_then(Value::as_bool)
    };
    provider.capabilities = Capabilities {
        tools: flag("capabilities", "tools").unwrap_or(true),
        streaming: flag("capabilities", "streaming").unwrap_or(true),
    };
    provider.verified = entry
        .get("verified")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    provider.max_output_tokens = entry
        .get("max_output_tokens")
        .and_then(Value::as_u64)
        .map(|tokens| tokens.clamp(16, 1_000_000) as u32);
    provider.context =
        entry
            .get("context_tokens")
            .and_then(Value::as_u64)
            .map_or(ContextBudget::Auto, |tokens| {
                ContextBudget::Tokens(tokens.clamp(
                    u64::from(ContextBudget::MIN_TOKENS),
                    u64::from(ContextBudget::MAX_TOKENS),
                ) as u32)
            });
    provider.thinking = text("thinking")
        .and_then(Thinking::from_key)
        .unwrap_or_default();
    if let Some(name) = text("name").filter(|name| !name.trim().is_empty()) {
        provider.name = name.to_string();
    }
    if let Some(base_url) = text("base_url").filter(|url| !url.trim().is_empty()) {
        provider.base_url = base_url.trim().to_string();
    }
    if let Some(model) = text("model") {
        provider.model = model.trim().to_string();
    }
    // Only a real `true` turns insecure connections on; anything else, a
    // missing field included, leaves them off.
    provider.allow_insecure = entry
        .get("allow_insecure")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    provider.key_host = text("key_host")
        .map(|host| host.trim().to_ascii_lowercase())
        .filter(|host| !host.is_empty());
    provider.key_header = text("key_header")
        .map(str::trim)
        .filter(|name| check_header_name(name).is_ok())
        .map(str::to_owned);
    let mut seen = HashSet::new();
    provider.extra_headers = entry
        .get("extra_header_names")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|name| check_header_name(name).is_ok())
        .filter(|name| seen.insert(name.to_ascii_lowercase()))
        .take(MAX_EXTRA_HEADERS)
        .map(|name| ExtraHeader::new(name, ""))
        .collect();
    provider.upgrade_key_binding();
    Some(provider)
}

/// The key store's service name.
pub const KEY_SERVICE: &str = "Aster Office";

/// The key store account for a provider's API key.
pub fn key_account(provider_id: &str) -> String {
    format!("ai.provider.{provider_id}.key")
}

/// A key store failure. The message never contains a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyStoreError(pub String);

impl fmt::Display for KeyStoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "key store: {}", self.0)
    }
}

impl std::error::Error for KeyStoreError {}

/// The id under which a provider's extra header values are kept in the key
/// store: not a provider's own id, so that the two never meet (provider ids
/// are plain words without a dot).
pub fn header_values_id(provider_id: &str) -> String {
    format!("{provider_id}.headers")
}

/// Keep the values of a provider's extra headers in the key store, as one
/// JSON object by name. An empty list removes them.
pub fn save_header_values(
    keys: &dyn KeyStore,
    provider_id: &str,
    headers: &[ExtraHeader],
) -> Result<(), KeyStoreError> {
    if headers.is_empty() {
        return keys.delete(&header_values_id(provider_id));
    }
    let mut object = Map::new();
    for header in headers {
        object.insert(header.name.clone(), Value::String(header.value.clone()));
    }
    keys.set(
        &header_values_id(provider_id),
        &Value::Object(object).to_string(),
    )
}

/// Remove the stored values of a provider's extra headers.
pub fn forget_header_values(keys: &dyn KeyStore, provider_id: &str) {
    let _ = keys.delete(&header_values_id(provider_id));
}

/// A copy of `config` with the values of its extra headers filled in from
/// the key store, for a request. A header without a stored value, or whose
/// name or value is not valid, is left out: nothing half-filled is sent.
pub fn with_header_values(config: &ProviderConfig, keys: &dyn KeyStore) -> ProviderConfig {
    let mut filled = config.clone();
    if config.extra_headers.is_empty() {
        return filled;
    }
    let stored = keys
        .get(&header_values_id(&config.id))
        .ok()
        .flatten()
        .and_then(|text| serde_json::from_str::<Map<String, Value>>(&text).ok())
        .unwrap_or_default();
    filled.extra_headers = config
        .extra_headers
        .iter()
        .filter_map(|header| {
            let value = stored.get(&header.name)?.as_str()?;
            check_header(&header.name, value).ok()?;
            Some(ExtraHeader::new(&header.name, value))
        })
        .collect();
    filled
}

/// Where API keys are kept, by provider id.
pub trait KeyStore: Send + Sync {
    /// The key, or `None` when there is none.
    fn get(&self, provider_id: &str) -> Result<Option<String>, KeyStoreError>;
    fn set(&self, provider_id: &str, key: &str) -> Result<(), KeyStoreError>;
    /// Remove the key; removing a key that is not there is not an error.
    fn delete(&self, provider_id: &str) -> Result<(), KeyStoreError>;
}

/// The operating system's key store, through `keyring`.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemKeyStore;

impl SystemKeyStore {
    fn entry(provider_id: &str) -> Result<keyring::Entry, KeyStoreError> {
        keyring::Entry::new(KEY_SERVICE, &key_account(provider_id))
            .map_err(|error| KeyStoreError(error.to_string()))
    }
}

impl KeyStore for SystemKeyStore {
    fn get(&self, provider_id: &str) -> Result<Option<String>, KeyStoreError> {
        match Self::entry(provider_id)?.get_password() {
            Ok(key) => Ok(Some(key)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(KeyStoreError(error.to_string())),
        }
    }

    fn set(&self, provider_id: &str, key: &str) -> Result<(), KeyStoreError> {
        Self::entry(provider_id)?
            .set_password(key)
            .map_err(|error| KeyStoreError(error.to_string()))
    }

    fn delete(&self, provider_id: &str) -> Result<(), KeyStoreError> {
        match Self::entry(provider_id)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(KeyStoreError(error.to_string())),
        }
    }
}

/// Reads each item of the inner store at most once: a key found earlier is
/// answered from memory (see the module doc for why). A lookup that finds
/// nothing is not remembered: it does not make the system ask, and not
/// remembering it lets a key saved by another running copy show up. Errors
/// are not remembered either. No `Debug`, so keys cannot end up in a log.
///
/// One lock covers the map and is held while the inner store is called, so
/// two threads asking for the same missing key reach the store once (one
/// prompt, not two). It cannot deadlock: the inner store never calls back
/// into this wrapper, and the lock is taken in no other place while another
/// lock is held. In the shell every call comes from the UI thread's
/// callbacks (worker threads receive the key by value), so the lock is only
/// ever waited for by a caller who would be waiting on the same prompt.
pub struct CachedKeyStore<S: KeyStore> {
    inner: S,
    known: Mutex<HashMap<String, String>>,
}

impl<S: KeyStore> CachedKeyStore<S> {
    pub fn new(inner: S) -> Self {
        Self {
            inner,
            known: Mutex::new(HashMap::new()),
        }
    }

    fn known(&self) -> std::sync::MutexGuard<'_, HashMap<String, String>> {
        self.known
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl<S: KeyStore> KeyStore for CachedKeyStore<S> {
    fn get(&self, provider_id: &str) -> Result<Option<String>, KeyStoreError> {
        let mut known = self.known();
        if let Some(key) = known.get(provider_id) {
            return Ok(Some(key.clone()));
        }
        let found = self.inner.get(provider_id)?;
        if let Some(key) = &found {
            known.insert(provider_id.to_string(), key.clone());
        }
        Ok(found)
    }

    fn set(&self, provider_id: &str, key: &str) -> Result<(), KeyStoreError> {
        let mut known = self.known();
        // Whatever happens, the old value is not current any more.
        known.remove(provider_id);
        self.inner.set(provider_id, key)?;
        known.insert(provider_id.to_string(), key.to_string());
        Ok(())
    }

    fn delete(&self, provider_id: &str) -> Result<(), KeyStoreError> {
        let mut known = self.known();
        // Forgotten even when the inner delete fails: a key that may or may
        // not be gone is not used from memory.
        known.remove(provider_id);
        self.inner.delete(provider_id)
    }
}

/// Keys in memory only: for tests, and for a session where the user chose
/// not to store the key. No `Debug`, so keys cannot end up in a log.
#[derive(Default)]
pub struct MemoryKeyStore {
    keys: Mutex<HashMap<String, String>>,
}

impl MemoryKeyStore {
    fn keys(&self) -> std::sync::MutexGuard<'_, HashMap<String, String>> {
        self.keys
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl KeyStore for MemoryKeyStore {
    fn get(&self, provider_id: &str) -> Result<Option<String>, KeyStoreError> {
        Ok(self.keys().get(provider_id).cloned())
    }

    fn set(&self, provider_id: &str, key: &str) -> Result<(), KeyStoreError> {
        self.keys().insert(provider_id.to_string(), key.to_string());
        Ok(())
    }

    fn delete(&self, provider_id: &str) -> Result<(), KeyStoreError> {
        self.keys().remove(provider_id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("ai.json");
        let mut settings = AiSettings::default();
        let mut local = ProviderConfig::from_preset("local", Preset::Custom);
        local.name = "Ollama".into();
        local.model = "qwen3:8b".into();
        settings.providers.push(local);
        let mut lan = ProviderConfig::from_preset("lan", Preset::Custom);
        lan.base_url = "http://192.168.1.5:8080/v1".into();
        lan.allow_insecure = true;
        lan.key_host = Some("http://192.168.1.5:8080".into());
        settings.providers.push(lan);
        settings.selected = Some("local".into());
        settings.redact = false;
        settings.max_steps = 10;
        settings.save(&path).unwrap();
        assert_eq!(AiSettings::load(&path), settings);
        let text = fs::read_to_string(&path).unwrap();
        let saved: Value = serde_json::from_str(&text).unwrap();
        for provider in saved["providers"].as_array().unwrap() {
            let fields: Vec<&str> = provider
                .as_object()
                .unwrap()
                .keys()
                .map(String::as_str)
                .collect();
            for field in &fields {
                assert!(
                    [
                        "id",
                        "kind",
                        "preset",
                        "name",
                        "base_url",
                        "model",
                        "allow_insecure",
                        "key_host",
                        "capabilities",
                        "verified",
                        "max_output_tokens",
                        "context_tokens",
                        "thinking",
                        "extra_header_names",
                        "key_header"
                    ]
                    .contains(field),
                    "no keys in the settings file: {field}"
                );
            }
        }
        assert_eq!(saved["providers"][4]["allow_insecure"], true);
        assert_eq!(saved["providers"][4]["key_host"], "http://192.168.1.5:8080");
        assert_eq!(saved["providers"][0]["allow_insecure"], false);
        assert_eq!(saved["providers"][0]["key_host"], Value::Null);
    }

    #[test]
    fn capabilities_budget_and_protocol_are_kept_and_old_files_still_load() {
        let mut settings = AiSettings::default();
        let id = settings.add_custom(ProviderKind::Anthropic, "http://localhost:4000");
        let second =
            settings.add_custom(ProviderKind::OpenAiCompatible, "http://localhost:1234/v1");
        let third =
            settings.add_custom(ProviderKind::OpenAiCompatible, "http://localhost:11434/v1");
        assert_eq!(
            (id.as_str(), second.as_str(), third.as_str()),
            ("custom", "custom-2", "custom-3")
        );
        let entry = settings
            .providers
            .iter_mut()
            .find(|p| p.id == second)
            .unwrap();
        entry.capabilities.tools = false;
        entry.capabilities.streaming = false;
        entry.verified = true;
        entry.context = ContextBudget::Tokens(16_384);
        entry.max_output_tokens = Some(1000);
        entry.thinking = Thinking::Medium;
        let loaded = AiSettings::from_json(&settings.to_json());
        assert_eq!(loaded, settings);
        assert_eq!(
            loaded.provider("custom").unwrap().kind,
            ProviderKind::Anthropic
        );
        assert_eq!(loaded.provider("custom-2").unwrap().name, "Custom 2");
        // A file from before: one Custom entry, none of the new fields.
        let old = json!({"providers": [
            {"id": "custom", "kind": "openai_compatible", "preset": "custom", "name": "Ollama",
             "base_url": "http://localhost:11434/v1", "model": "qwen3:8b"}
        ]});
        let loaded = AiSettings::from_json(&old);
        let entry = loaded.provider("custom").unwrap();
        assert_eq!(entry.name, "Ollama");
        assert_eq!(entry.capabilities, Capabilities::default());
        assert_eq!(entry.context, ContextBudget::Auto);
        assert!(!entry.verified && entry.max_output_tokens.is_none());
        assert_eq!(entry.thinking, Thinking::Off);
        // Strange values are clamped, not trusted.
        let odd = json!({"providers": [
            {"id": "x", "preset": "custom", "kind": "openai_compatible", "context_tokens": 5, "max_output_tokens": 0,
             "capabilities": {"tools": "yes"}, "thinking": "extreme"}
        ]});
        let entry = AiSettings::from_json(&odd).provider("x").unwrap().clone();
        assert_eq!(
            entry.context,
            ContextBudget::Tokens(ContextBudget::MIN_TOKENS)
        );
        assert_eq!(entry.max_output_tokens, Some(16));
        assert!(entry.capabilities.tools);
        assert_eq!(entry.thinking, Thinking::Off, "an unknown level is off");
    }

    #[test]
    fn removing_the_selected_entry_selects_another() {
        let mut settings = AiSettings::default();
        let id = settings.add_custom(ProviderKind::OpenAiCompatible, "http://localhost:1234/v1");
        settings.selected = Some(id.clone());
        assert!(settings.remove_provider(&id));
        assert_eq!(settings.selected.as_deref(), Some("anthropic"));
        assert!(!settings.remove_provider(&id));
    }

    #[test]
    fn insecure_and_key_host_default_to_off_and_none() {
        let value = json!({
            "providers": [
                {"id": "old", "kind": "openai_compatible", "base_url": "http://10.0.0.2/v1"},
                {"id": "odd", "kind": "openai_compatible", "allow_insecure": "true", "key_host": 5},
                {"id": "blank", "kind": "openai_compatible", "allow_insecure": 1, "key_host": "  "},
                {"id": "set", "kind": "openai_compatible", "allow_insecure": true, "key_host": " API.Example.com "}
            ]
        });
        let settings = AiSettings::from_json(&value);
        for id in ["old", "odd", "blank"] {
            let provider = settings.provider(id).unwrap();
            assert!(!provider.allow_insecure, "{id}");
            assert_eq!(provider.key_host, None, "{id}");
        }
        let set = settings.provider("set").unwrap();
        assert!(set.allow_insecure);
        // A bare host on another address than the provider's: kept, and it
        // matches nothing until the key is saved again.
        assert_eq!(set.key_host.as_deref(), Some("api.example.com"));
        assert!(!set.key_matches_host());
        // On the provider's own address it becomes that address's origin.
        let older = AiSettings::from_json(&json!({
            "providers": [{"id": "lan", "kind": "openai_compatible",
                "base_url": "http://192.168.1.5:8080/v1", "key_host": "192.168.1.5"}]
        }));
        assert_eq!(
            older.provider("lan").unwrap().key_host.as_deref(),
            Some("http://192.168.1.5:8080")
        );
        // Defaults have neither.
        for provider in AiSettings::default().providers {
            assert!(!provider.allow_insecure);
            assert_eq!(provider.key_host, None);
        }
    }

    #[test]
    fn missing_and_odd_fields_fall_back_to_defaults() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            AiSettings::load(&dir.path().join("absent.json")),
            AiSettings::default()
        );
        let defaults = AiSettings::default();
        assert_eq!(defaults.selected.as_deref(), Some("anthropic"));
        assert!(defaults.redact);
        assert_eq!(defaults.max_steps, 25);
        assert_eq!(
            defaults.selected_provider().unwrap().model,
            "claude-opus-5-5"
        );

        let value = json!({
            "providers": [
                {"id": "a", "kind": "anthropic", "unknown": 1},
                {"id": "a", "kind": "openai_compatible"},
                {"kind": "anthropic"},
                {"id": "o", "preset": "openai", "model": " gpt-x "},
                {"id": "c", "kind": "openai_compatible", "base_url": "http://127.0.0.1:8080/v1"},
                "not an object"
            ],
            "selected": "gone",
            "redact": "yes",
            "max_steps": 1000,
            "future_field": true
        });
        let settings = AiSettings::from_json(&value);
        let ids: Vec<&str> = settings.providers.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["a", "o", "c"]);
        assert_eq!(settings.providers[0].base_url, "https://api.anthropic.com");
        assert_eq!(settings.providers[0].model, "claude-opus-5-5");
        assert_eq!(settings.providers[1].kind, ProviderKind::OpenAiCompatible);
        assert_eq!(settings.providers[1].base_url, "https://api.openai.com/v1");
        assert_eq!(settings.providers[1].model, "gpt-x");
        assert_eq!(settings.providers[2].preset, Preset::Custom);
        assert_eq!(settings.selected.as_deref(), Some("a"));
        assert!(settings.redact);
        assert_eq!(settings.max_steps, MAX_STEPS_LIMIT);

        let broken = dir.path().join("broken.json");
        fs::write(&broken, "{ not json").unwrap();
        assert_eq!(AiSettings::load(&broken), AiSettings::default());
    }

    #[derive(Default)]
    struct Counting {
        keys: Mutex<HashMap<String, String>>,
        gets: std::sync::atomic::AtomicUsize,
        fail_get: std::sync::atomic::AtomicBool,
        fail_set: std::sync::atomic::AtomicBool,
        fail_delete: std::sync::atomic::AtomicBool,
    }

    impl Counting {
        fn gets(&self) -> usize {
            self.gets.load(std::sync::atomic::Ordering::SeqCst)
        }
        fn flag(flag: &std::sync::atomic::AtomicBool, on: bool) {
            flag.store(on, std::sync::atomic::Ordering::SeqCst);
        }
        fn failing(flag: &std::sync::atomic::AtomicBool) -> bool {
            flag.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    impl KeyStore for Counting {
        fn get(&self, id: &str) -> Result<Option<String>, KeyStoreError> {
            self.gets.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(20));
            if Self::failing(&self.fail_get) {
                return Err(KeyStoreError("denied".into()));
            }
            Ok(self.keys.lock().unwrap().get(id).cloned())
        }
        fn set(&self, id: &str, key: &str) -> Result<(), KeyStoreError> {
            if Self::failing(&self.fail_set) {
                return Err(KeyStoreError("locked".into()));
            }
            self.keys.lock().unwrap().insert(id.into(), key.into());
            Ok(())
        }
        fn delete(&self, id: &str) -> Result<(), KeyStoreError> {
            if Self::failing(&self.fail_delete) {
                return Err(KeyStoreError("locked".into()));
            }
            self.keys.lock().unwrap().remove(id);
            Ok(())
        }
    }

    #[test]
    fn a_cached_key_is_read_from_the_store_once() {
        let cache = CachedKeyStore::new(Counting::default());
        cache
            .inner
            .keys
            .lock()
            .unwrap()
            .insert("a".into(), "k1".into());
        assert_eq!(cache.get("a").unwrap().as_deref(), Some("k1"));
        assert_eq!(cache.get("a").unwrap().as_deref(), Some("k1"));
        assert_eq!(cache.inner.gets(), 1);
    }

    #[test]
    fn an_error_is_not_remembered_and_nor_is_no_entry() {
        let cache = CachedKeyStore::new(Counting::default());
        Counting::flag(&cache.inner.fail_get, true);
        assert!(cache.get("a").is_err());
        Counting::flag(&cache.inner.fail_get, false);
        assert_eq!(cache.get("a").unwrap(), None);
        assert_eq!(cache.inner.gets(), 2);
        // Not remembered: a key saved by another copy shows up.
        cache
            .inner
            .keys
            .lock()
            .unwrap()
            .insert("a".into(), "k1".into());
        assert_eq!(cache.get("a").unwrap().as_deref(), Some("k1"));
        assert_eq!(cache.inner.gets(), 3);
    }

    #[test]
    fn set_is_remembered_and_a_failed_set_leaves_no_stale_value() {
        let cache = CachedKeyStore::new(Counting::default());
        cache.set("a", "k1").unwrap();
        assert_eq!(cache.get("a").unwrap().as_deref(), Some("k1"));
        assert_eq!(cache.inner.gets(), 0);
        Counting::flag(&cache.inner.fail_set, true);
        assert!(cache.set("a", "k2").is_err());
        // The inner store still has k1; the next get reads it.
        assert_eq!(cache.get("a").unwrap().as_deref(), Some("k1"));
        assert_eq!(cache.inner.gets(), 1);
    }

    #[test]
    fn delete_forgets_the_key_even_when_the_store_refuses() {
        let cache = CachedKeyStore::new(Counting::default());
        cache.set("a", "k1").unwrap();
        cache.delete("a").unwrap();
        assert_eq!(cache.get("a").unwrap(), None);
        assert_eq!(cache.inner.gets(), 1);
        cache.set("a", "k1").unwrap();
        Counting::flag(&cache.inner.fail_delete, true);
        assert!(cache.delete("a").is_err());
        assert_eq!(cache.get("a").unwrap().as_deref(), Some("k1"));
        assert_eq!(cache.inner.gets(), 2);
    }

    #[test]
    fn two_threads_asking_at_once_reach_the_store_once() {
        let cache = std::sync::Arc::new(CachedKeyStore::new(Counting::default()));
        cache
            .inner
            .keys
            .lock()
            .unwrap()
            .insert("a".into(), "k1".into());
        let handles: Vec<_> = (0..2)
            .map(|_| {
                let cache = cache.clone();
                std::thread::spawn(move || cache.get("a").unwrap())
            })
            .collect();
        for handle in handles {
            assert_eq!(handle.join().unwrap().as_deref(), Some("k1"));
        }
        assert_eq!(cache.inner.gets(), 1);
    }

    #[test]
    fn header_values_go_through_the_cache_as_before() {
        let mut gateway = ProviderConfig::from_preset("gw", Preset::Custom);
        gateway.extra_headers = vec![ExtraHeader::new("x-team", "blue-secret")];
        let mut stored = gateway.clone();
        for header in &mut stored.extra_headers {
            header.value.clear();
        }
        let cache = CachedKeyStore::new(Counting::default());
        save_header_values(&cache, "gw", &gateway.extra_headers).unwrap();
        let filled = with_header_values(&stored, &cache);
        assert_eq!(filled.extra_headers, gateway.extra_headers);
        let again = with_header_values(&stored, &cache);
        assert_eq!(again.extra_headers, gateway.extra_headers);
        assert_eq!(cache.inner.gets(), 0);
        forget_header_values(&cache, "gw");
        assert!(with_header_values(&stored, &cache).extra_headers.is_empty());
    }

    #[test]
    fn keys_are_stored_by_provider() {
        assert_eq!(key_account("anthropic"), "ai.provider.anthropic.key");
        let store = MemoryKeyStore::default();
        assert_eq!(store.get("a").unwrap(), None);
        store.set("a", "k1").unwrap();
        assert_eq!(store.get("a").unwrap().as_deref(), Some("k1"));
        store.delete("a").unwrap();
        store.delete("a").unwrap();
        assert_eq!(store.get("a").unwrap(), None);
    }

    #[test]
    fn header_names_are_kept_in_the_file_and_values_in_the_key_store() {
        let mut settings = AiSettings::default();
        let mut gateway = ProviderConfig::from_preset("gw", Preset::Custom);
        gateway.extra_headers = vec![
            ExtraHeader::new("x-team", "blue-secret"),
            ExtraHeader::new("x-other", "green-secret"),
        ];
        gateway.key_header = Some("api-key".into());
        settings.providers.push(gateway.clone());
        let text = settings.to_json().to_string();
        assert!(text.contains("x-team") && text.contains("api-key"));
        assert!(!text.contains("blue-secret") && !text.contains("green-secret"));
        let back = AiSettings::from_json(&settings.to_json());
        let loaded = back.provider("gw").unwrap();
        assert_eq!(loaded.key_header.as_deref(), Some("api-key"));
        let names: Vec<&str> = loaded
            .extra_headers
            .iter()
            .map(|h| h.name.as_str())
            .collect();
        assert_eq!(names, ["x-team", "x-other"]);
        assert!(loaded.extra_headers.iter().all(|h| h.value.is_empty()));

        let keys = MemoryKeyStore::default();
        save_header_values(&keys, "gw", &gateway.extra_headers).unwrap();
        let filled = with_header_values(loaded, &keys);
        assert_eq!(filled.extra_headers, gateway.extra_headers);
        forget_header_values(&keys, "gw");
        assert!(with_header_values(loaded, &keys).extra_headers.is_empty());
    }

    #[test]
    fn a_settings_file_cannot_bring_in_a_bad_header_name() {
        let value = json!({"providers": [{
            "id": "gw", "preset": "custom", "kind": "openai_compatible",
            "extra_header_names": ["Host", "x ok", "x-ok", "X-OK", "content-length", "x-two"],
            "key_header": "bad name"
        }]});
        let settings = AiSettings::from_json(&value);
        let gw = settings.provider("gw").unwrap();
        let names: Vec<&str> = gw.extra_headers.iter().map(|h| h.name.as_str()).collect();
        assert_eq!(names, ["x-ok", "x-two"]);
        assert_eq!(gw.key_header, None);
    }
}
