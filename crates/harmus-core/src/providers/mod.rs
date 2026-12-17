//! Model providers: the layer that talks to every kind of model.
//!
//! - Anthropic native protocol
//! - OpenAI-compatible protocol (OpenAI, OpenRouter, Groq, DeepSeek, Mistral,
//!   xAI, Together, Fireworks, custom endpoints, Ollama's /v1, LM Studio,
//!   llama.cpp — anything with a `/chat/completions`)
//! - Google Gemini native protocol
//! - A mock provider used by the test-suite and `harmus doctor`

use crate::types::{AssistantTurn, Message, ModelInfo, ProviderKind, StreamEvent, ToolSpec};
use serde_json::{json, Value};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

pub mod anthropic;
pub mod google;
pub mod mock;
pub mod openai_compat;

/// One chat request to a provider.
pub struct ChatRequest<'a> {
    pub messages: &'a [Message],
    pub system: &'a str,
    pub tools: &'a [ToolSpec],
    pub max_tokens: u32,
}

/// A model provider.
pub trait Provider: Send + Sync {
    /// Provider id (`anthropic`, `openai`, `ollama`, custom...).
    fn id(&self) -> &str;
    /// HTTP base URL.
    fn api_base(&self) -> &str;
    fn kind(&self) -> ProviderKind {
        ProviderKind::Api
    }
    /// List models offered by this provider (live when possible, catalog
    /// fallback).
    fn list_models(&self) -> Result<Vec<ModelInfo>, String>;
    /// Stream one chat completion. `emit` receives deltas; returns the
    /// finished turn.
    fn chat(
        &self,
        req: &ChatRequest<'_>,
        emit: &mut dyn FnMut(StreamEvent),
        cancel: &AtomicBool,
    ) -> Result<AssistantTurn, String>;
}

/// Shared HTTP agent: bounded timeouts, no redirects weirdness.
pub(crate) fn http() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout(Duration::from_secs(600))
        .build()
}

/// Probe whether a local OpenAI-compatible runtime answers at `base`.
pub fn probe_local(base: &str) -> bool {
    let url = format!("{}/models", base.trim_end_matches('/'));
    http()
        .get(&url)
        .timeout(Duration::from_secs(3))
        .call()
        .map(|r| r.status() < 400)
        .unwrap_or(false)
}

/// Catalog models for `harmus-core models` when a live list is unavailable.
/// Entries are `name, context window` per provider.
pub fn catalog_models(provider: &str, base_url: &str, kind: ProviderKind) -> Vec<ModelInfo> {
    let entries: &[(&str, u64)] = match provider {
        "anthropic" => &[
            ("claude-opus-4-1-20250805", 200_000),
            ("claude-sonnet-4-5-20250929", 200_000),
            ("claude-sonnet-4-20250514", 200_000),
            ("claude-haiku-4-5-20251029", 200_000),
        ],
        "openai" => &[
            ("gpt-5.1", 400_000),
            ("gpt-5", 400_000),
            ("gpt-5-mini", 400_000),
            ("o3", 200_000),
        ],
        "google" => &[
            ("gemini-2.5-pro", 1_048_576),
            ("gemini-2.5-flash", 1_048_576),
        ],
        "openrouter" => &[("openrouter/auto", 0)],
        "groq" => &[
            ("llama-3.3-70b-versatile", 128_000),
            ("qwen/qwen3-32b", 128_000),
        ],
        "deepseek" => &[
            ("deepseek-chat", 128_000),
            ("deepseek-reasoner", 128_000),
        ],
        "mistral" => &[
            ("mistral-large-latest", 128_000),
            ("devstral-medium-latest", 128_000),
            ("codestral-latest", 256_000),
        ],
        "xai" => &[
            ("grok-4", 256_000),
            ("grok-4-fast-non-reasoning", 2_000_000),
        ],
        "together" => &[
            ("meta-llama/Llama-3.3-70B-Instruct-Turbo", 131_072),
            ("Qwen/Qwen2.5-72B-Instruct-Turbo", 32_768),
        ],
        "fireworks" => &[
            ("accounts/fireworks/models/llama-v3p3-70b-instruct", 131_072),
            ("accounts/fireworks/models/kimi-k2-instruct", 131_072),
        ],
        // Unknown/custom: fall back to a probe.
        _ => &[],
    };
    let _ = base_url;
    entries
        .iter()
        .map(|(m, ctx)| ModelInfo {
            id: format!("{provider}/{m}"),
            provider: provider.to_string(),
            model: m.to_string(),
            name: m.to_string(),
            kind,
            context: (*ctx > 0).then_some(*ctx),
            default: None,
        })
        .collect()
}

/// Format a ureq error with the response body when the server answered.
pub(crate) fn http_error(provider: &str, e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(code, resp) => {
            let body = resp.into_string().unwrap_or_default();
            format!("{provider} error {code}: {}", crate::util::truncate_str(&body, 2000))
        }
        ureq::Error::Transport(t) => format!("{provider} transport error: {t}"),
    }
}

/// JSON schema fragment for a tool in OpenAI style.
pub(crate) fn openai_tool(spec: &ToolSpec) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": spec.name,
            "description": spec.description,
            "parameters": spec.input_schema,
        }
    })
}

/// Parse an SSE stream line-by-line: yields each `data:` payload.
pub(crate) struct SseLines<R: std::io::BufRead> {
    reader: R,
    data_prefix: &'static str,
}

impl<R: std::io::BufRead> SseLines<R> {
    pub fn new(reader: R, data_prefix: &'static str) -> Self {
        SseLines { reader, data_prefix }
    }
}

impl<R: std::io::BufRead> Iterator for SseLines<R> {
    type Item = Result<String, String>;
    fn next(&mut self) -> Option<Self::Item> {
        let mut line = String::new();
        loop {
            line.clear();
            match self.reader.read_line(&mut line) {
                Ok(0) => return None,
                Ok(_) => {
                    let trimmed = line.trim_end();
                    if let Some(data) = trimmed.strip_prefix(self.data_prefix) {
                        let data = data.strip_prefix(' ').unwrap_or(data);
                        if data == "[DONE]" {
                            return None;
                        }
                        return Some(Ok(data.to_string()));
                    }
                    // other event lines are ignored
                }
                Err(e) => return Some(Err(e.to_string())),
            }
        }
    }
}
