//! Configuration: global `~/.harmus/config.json`, project `.harmus/settings.json`,
//! environment overrides, and model resolution across all provider types
//! (API providers, local runtimes, and custom OpenAI-compatible endpoints).

use crate::providers::{self, anthropic, google, openai_compat, Provider};
use crate::types::ProviderKind;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Per-provider settings from config files.
#[derive(Debug, Clone, Default)]
pub struct ProviderProfile {
    pub base_url: Option<String>,
    pub api_key: Option<String>,
    pub kind: Option<String>,
}

/// A provider definition after config + env resolution.
#[derive(Debug, Clone)]
pub struct ProviderDef {
    pub id: String,
    pub kind: String,
    pub base_url: String,
    pub api_key: Option<String>,
    pub builtin: bool,
}

/// Merged runtime configuration.
#[derive(Debug, Clone, Default)]
pub struct Config {
    pub model: Option<String>,
    pub default_provider: Option<String>,
    pub providers: BTreeMap<String, ProviderProfile>,
    /// Run `bash` tool calls only after user confirmation (TUI asks).
    pub confirm_bash: bool,
    /// Hard cap on agent turns per request.
    pub max_turns: u32,
    /// Project root (dir containing `.harmus`/`.harmusignore`/`.git`), else cwd.
    pub project_root: PathBuf,
}

pub const DEFAULT_MAX_TURNS: u32 = 48;

impl Config {
    /// Load and merge: global config, project settings, then env overrides.
    pub fn load(cwd: &Path) -> Config {
        let mut cfg = Config {
            max_turns: DEFAULT_MAX_TURNS,
            project_root: find_project_root(cwd),
            ..Config::default()
        };

        let global = read_json_file(&crate::util::global_agent_dir().join("config.json"));
        let project = read_json_file(&cfg.project_root.join(".harmus").join("settings.json"));

        apply_settings(&mut cfg, &global);
        apply_settings(&mut cfg, &project);

        if let Some(m) = crate::util::env_prefixed("MODEL") {
            cfg.model = Some(m);
        }
        if let Some(p) = crate::util::env_prefixed("PROVIDER") {
            cfg.default_provider = Some(p);
        }
        if let Ok(t) = std::env::var("HARMUS_MAX_TURNS") {
            if let Ok(n) = t.parse::<u32>() {
                cfg.max_turns = n;
            }
        }
        cfg
    }

    /// All provider definitions: builtins (with env keys) plus user-defined.
    pub fn provider_defs(&self) -> Vec<ProviderDef> {
        let mut out: Vec<ProviderDef> = Vec::new();
        let api_key = |env: &str, id: &str| -> Option<String> {
            crate::util::env_prefixed(env).or_else(|| self.providers.get(id).and_then(|p| p.api_key.clone()))
        };
        let custom = |id: &str| self.providers.get(id).cloned().unwrap_or_default();

        out.push(ProviderDef {
            id: "anthropic".into(),
            kind: "anthropic".into(),
            base_url: api_key("ANTHROPIC_BASE_URL", "anthropic")
                .or_else(|| custom("anthropic").base_url)
                .unwrap_or_else(|| "https://api.anthropic.com".into()),
            api_key: api_key("ANTHROPIC_API_KEY", "anthropic"),
            builtin: true,
        });
        out.push(ProviderDef {
            id: "openai".into(),
            kind: "openai".into(),
            base_url: api_key("OPENAI_BASE_URL", "openai")
                .or_else(|| custom("openai").base_url)
                .unwrap_or_else(|| "https://api.openai.com/v1".into()),
            api_key: api_key("OPENAI_API_KEY", "openai"),
            builtin: true,
        });
        out.push(ProviderDef {
            id: "google".into(),
            kind: "google".into(),
            base_url: custom("google").base_url.unwrap_or_else(|| "https://generativelanguage.googleapis.com".into()),
            api_key: api_key("GEMINI_API_KEY", "google")
                .or_else(|| crate::util::env_prefixed("GOOGLE_API_KEY"))
                .or_else(|| custom("google").api_key),
            builtin: true,
        });
        out.push(ProviderDef {
            id: "openrouter".into(),
            kind: "openai".into(),
            base_url: custom("openrouter").base_url.unwrap_or_else(|| "https://openrouter.ai/api/v1".into()),
            api_key: api_key("OPENROUTER_API_KEY", "openrouter"),
            builtin: true,
        });
        out.push(ProviderDef {
            id: "groq".into(),
            kind: "openai".into(),
            base_url: custom("groq").base_url.unwrap_or_else(|| "https://api.groq.com/openai/v1".into()),
            api_key: api_key("GROQ_API_KEY", "groq"),
            builtin: true,
        });
        out.push(ProviderDef {
            id: "deepseek".into(),
            kind: "openai".into(),
            base_url: custom("deepseek").base_url.unwrap_or_else(|| "https://api.deepseek.com/v1".into()),
            api_key: api_key("DEEPSEEK_API_KEY", "deepseek"),
            builtin: true,
        });
        out.push(ProviderDef {
            id: "mistral".into(),
            kind: "openai".into(),
            base_url: custom("mistral").base_url.unwrap_or_else(|| "https://api.mistral.ai/v1".into()),
            api_key: api_key("MISTRAL_API_KEY", "mistral"),
            builtin: true,
        });
        out.push(ProviderDef {
            id: "xai".into(),
            kind: "openai".into(),
            base_url: custom("xai").base_url.unwrap_or_else(|| "https://api.x.ai/v1".into()),
            api_key: api_key("XAI_API_KEY", "xai"),
            builtin: true,
        });
        out.push(ProviderDef {
            id: "together".into(),
            kind: "openai".into(),
            base_url: custom("together").base_url.unwrap_or_else(|| "https://api.together.xyz/v1".into()),
            api_key: api_key("TOGETHER_API_KEY", "together"),
            builtin: true,
        });
        out.push(ProviderDef {
            id: "fireworks".into(),
            kind: "openai".into(),
            base_url: custom("fireworks").base_url.unwrap_or_else(|| "https://api.fireworks.ai/inference/v1".into()),
            api_key: api_key("FIREWORKS_API_KEY", "fireworks"),
            builtin: true,
        });
        out.push(ProviderDef {
            id: "ollama".into(),
            kind: "openai".into(),
            base_url: crate::util::env_prefixed("OLLAMA_HOST")
                .map(normalize_ollama_host)
                .or_else(|| custom("ollama").base_url)
                .unwrap_or_else(|| "http://localhost:11434/v1".into()),
            api_key: None,
            builtin: true,
        });
        out.push(ProviderDef {
            id: "local".into(),
            kind: "openai".into(),
            base_url: crate::util::env_prefixed("LOCAL_BASE_URL")
                .or_else(|| custom("local").base_url)
                .unwrap_or_else(|| "http://localhost:1234/v1".into()),
            api_key: custom("local").api_key,
            builtin: true,
        });

        // User-defined providers from config: any name, OpenAI-compatible by default.
        for (id, profile) in &self.providers {
            if out.iter().any(|d| d.id == *id) {
                continue;
            }
            out.push(ProviderDef {
                id: id.clone(),
                kind: profile.kind.clone().unwrap_or_else(|| "openai".into()),
                base_url: profile.base_url.clone().unwrap_or_default(),
                api_key: profile.api_key.clone(),
                builtin: false,
            });
        }
        out
    }

    pub fn provider_def(&self, id: &str) -> Option<ProviderDef> {
        self.provider_defs().into_iter().find(|d| d.id == id)
    }

    /// Default model for a provider id, when nothing is configured.
    pub fn default_model_for(provider: &str) -> &'static str {
        match provider {
            "anthropic" => "claude-sonnet-4-5-20250929",
            "openai" => "gpt-5.1",
            "google" => "gemini-2.5-pro",
            "openrouter" => "openrouter/auto",
            "groq" => "llama-3.3-70b-versatile",
            "deepseek" => "deepseek-chat",
            "mistral" => "mistral-large-latest",
            "xai" => "grok-4",
            "together" => "meta-llama/Llama-3.3-70B-Instruct-Turbo",
            "fireworks" => "accounts/fireworks/models/llama-v3p3-70b-instruct",
            _ => "",
        }
    }

    /// Auto-detect the first usable provider: env API keys first, then a
    /// reachable local runtime.
    pub fn autodetect_provider(&self) -> Option<ProviderDef> {
        for env_name in ["ANTHROPIC_API_KEY", "OPENAI_API_KEY", "GEMINI_API_KEY", "OPENROUTER_API_KEY", "GROQ_API_KEY", "DEEPSEEK_API_KEY", "MISTRAL_API_KEY", "XAI_API_KEY", "TOGETHER_API_KEY", "FIREWORKS_API_KEY"] {
            if crate::util::env_prefixed(env_name).is_some() {
                let id = match env_name {
                    "ANTHROPIC_API_KEY" => "anthropic",
                    "OPENAI_API_KEY" => "openai",
                    "GEMINI_API_KEY" => "google",
                    "OPENROUTER_API_KEY" => "openrouter",
                    "GROQ_API_KEY" => "groq",
                    "DEEPSEEK_API_KEY" => "deepseek",
                    "MISTRAL_API_KEY" => "mistral",
                    "XAI_API_KEY" => "xai",
                    "TOGETHER_API_KEY" => "together",
                    _ => "fireworks",
                };
                if let Some(def) = self.provider_def(id) {
                    return Some(def);
                }
            }
        }
        // Local runtimes.
        for id in ["ollama", "local"] {
            if let Some(def) = self.provider_def(id) {
                if providers::probe_local(&def.base_url) {
                    return Some(def);
                }
            }
        }
        None
    }

    /// Resolve a model id into a concrete provider + model name.
    /// Accepts `provider/model`, a bare model name (resolved through the
    /// default/autodetected provider), or a configured default.
    pub fn resolve_model(&self, requested: Option<&str>) -> Result<ResolvedModel, String> {
        let raw = requested
            .map(|s| s.to_string())
            .or_else(|| self.model.clone());

        let def = match raw {
            Some(r) if r.starts_with("mock/") => {
                // The offline test provider is always available.
                ResolvedModel {
                    def: ProviderDef {
                        id: "mock".into(),
                        kind: "mock".into(),
                        base_url: "mock://local".into(),
                        api_key: None,
                        builtin: true,
                    },
                    model: r.trim_start_matches("mock/").to_string(),
                }
            }
            Some(r) if r.contains('/') => {
                let (provider, model) = r.split_once('/').unwrap();
                let def = self
                    .provider_def(provider)
                    .ok_or_else(|| format!("unknown provider `{provider}` — add it under providers in ~/.harmus/config.json or .harmus/settings.json"))?;
                // Provider-qualified id: keep the remainder verbatim (e.g. openrouter vendor/model).
                ResolvedModel { def, model: model.to_string() }
            }
            Some(r) => {
                // Bare model name: try it against the default provider, then
                // autodetected.
                let candidates: Vec<ProviderDef> = self
                    .default_provider
                    .as_deref()
                    .and_then(|p| self.provider_def(p))
                    .into_iter()
                    .chain(self.autodetect_provider())
                    .collect();
                let def = candidates
                    .first()
                    .cloned()
                    .ok_or_else(|| "no provider configured: set a model with `harmus models set <provider/model>` or export an API key".to_string())?;
                ResolvedModel { def, model: r }
            }
            None => {
                let def = self
                    .default_provider
                    .as_deref()
                    .and_then(|p| self.provider_def(p))
                    .or_else(|| self.autodetect_provider())
                    .ok_or_else(|| "no model configured: run `harmus models` to pick one, or export an API key".to_string())?;
                let model = Config::default_model_for(&def.id).to_string();
                if model.is_empty() {
                    return Err(format!(
                        "no default model for provider `{}` — set one explicitly, e.g. `{}/<model>`",
                        def.id, def.id
                    ));
                }
                ResolvedModel { def, model }
            }
        };
        Ok(def)
    }
}

/// A provider definition with the chosen model name.
#[derive(Debug, Clone)]
pub struct ResolvedModel {
    pub def: ProviderDef,
    pub model: String,
}

impl ResolvedModel {
    pub fn id(&self) -> String {
        format!("{}/{}", self.def.id, self.model)
    }
    pub fn kind(&self) -> ProviderKind {
        if self.def.id == "ollama" || self.def.id == "local" || !self.def.builtin {
            if self.def.base_url.starts_with("http://localhost") || self.def.base_url.starts_with("http://127.") {
                return ProviderKind::Local;
            }
        }
        ProviderKind::Api
    }
}

/// A live provider instance bound to a resolved model.
pub fn instantiate(resolved: &ResolvedModel) -> Box<dyn Provider> {
    let def = &resolved.def;
    match def.kind.as_str() {
        "anthropic" => Box::new(anthropic::AnthropicProvider::new(def.base_url.clone(), def.api_key.clone(), resolved.model.clone())),
        "google" => Box::new(google::GoogleProvider::new(def.base_url.clone(), def.api_key.clone(), resolved.model.clone())),
        _ => Box::new(openai_compat::OpenAiCompatibleProvider::new(def.id.clone(), def.base_url.clone(), def.api_key.clone(), resolved.model.clone())),
    }
}

fn normalize_ollama_host(host: String) -> String {
    // OLLAMA_HOST is host:port without scheme; the OpenAI-compatible endpoint is /v1.
    let host = if host.starts_with("http://") || host.starts_with("https://") {
        host.trim_end_matches('/').to_string()
    } else {
        format!("http://{host}")
    };
    if host.ends_with("/v1") {
        host
    } else {
        format!("{host}/v1")
    }
}

/// Find the project root: nearest ancestor of `cwd` with `.harmus` or
/// `.harmusignore`; fall back to a `.git`-containing ancestor; then cwd.
pub fn find_project_root(cwd: &Path) -> PathBuf {
    let abs = crate::util::absolute(cwd);
    let mut dir: Option<&Path> = Some(abs.as_path());
    while let Some(d) = dir {
        if d.join(".harmus").is_dir() || d.join(".harmusignore").is_file() {
            return d.to_path_buf();
        }
        dir = d.parent();
    }
    let mut dir: Option<&Path> = Some(abs.as_path());
    while let Some(d) = dir {
        if d.join(".git").exists() {
            return d.to_path_buf();
        }
        dir = d.parent();
    }
    abs
}

fn read_json_file(path: &Path) -> Value {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_else(|_| json!({})),
        Err(_) => json!({}),
    }
}

fn apply_settings(cfg: &mut Config, v: &Value) {
    let obj = v.as_object().cloned().unwrap_or_else(Map::new);
    if let Some(m) = obj.get("model").and_then(Value::as_str) {
        cfg.model = Some(m.to_string());
    }
    if let Some(p) = obj.get("defaultProvider").and_then(Value::as_str) {
        cfg.default_provider = Some(p.to_string());
    }
    if let Some(b) = obj.get("confirmBash").and_then(Value::as_bool) {
        cfg.confirm_bash = b;
    }
    if let Some(t) = obj.get("maxTurns").and_then(Value::as_u64) {
        cfg.max_turns = t.min(10_000) as u32;
    }
    if let Some(providers) = obj.get("providers").and_then(Value::as_object) {
        for (id, pv) in providers {
            let profile = cfg.providers.entry(id.clone()).or_default();
            if let Some(u) = pv.get("baseUrl").and_then(Value::as_str) {
                profile.base_url = Some(u.to_string());
            }
            if let Some(k) = pv.get("apiKey").and_then(Value::as_str) {
                profile.api_key = Some(k.to_string());
            }
            if let Some(k) = pv.get("kind").and_then(Value::as_str) {
                profile.kind = Some(k.to_string());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_qualified_model() {
        let cfg = Config::default();
        let m = cfg.resolve_model(Some("anthropic/claude-sonnet-4-5-20250929")).unwrap();
        assert_eq!(m.def.id, "anthropic");
        assert_eq!(m.model, "claude-sonnet-4-5-20250929");
    }

    #[test]
    fn resolve_openrouter_slashes_kept() {
        let cfg = Config::default();
        let m = cfg.resolve_model(Some("openrouter/anthropic/claude-sonnet-4-5")).unwrap();
        assert_eq!(m.def.id, "openrouter");
        assert_eq!(m.model, "anthropic/claude-sonnet-4-5");
    }

    #[test]
    fn project_root_detects_harmus_dir() {
        let dir = std::env::temp_dir().join(format!("harmus-test-{}", crate::util::short_id()));
        std::fs::create_dir_all(dir.join(".harmus")).unwrap();
        assert_eq!(find_project_root(&dir), dir);
        // Nested dir still resolves to root.
        std::fs::create_dir_all(dir.join("sub/sub")).unwrap();
        assert_eq!(find_project_root(&dir.join("sub/sub")), dir);
    }
}
