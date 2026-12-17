//! OpenAI-compatible provider: `/chat/completions` with SSE streaming.
//!
//! One implementation covers every OpenAI-shaped endpoint — hosted APIs
//! (OpenAI, OpenRouter, Groq, DeepSeek, Mistral, xAI, Together, Fireworks)
//! and local runtimes (Ollama's /v1, LM Studio, llama.cpp's server, vLLM,
//! LiteLLM) plus any custom endpoint configured by the user.

use super::*;
use crate::types::{ContentBlock, ModelInfo, Role, Usage};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};

pub struct OpenAiCompatibleProvider {
    pub provider_id: String,
    pub base_url: String,
    pub api_key: Option<String>,
    pub model: String,
}

impl OpenAiCompatibleProvider {
    pub fn new(provider_id: String, base_url: String, api_key: Option<String>, model: String) -> Self {
        OpenAiCompatibleProvider { provider_id, base_url, api_key, model }
    }

    fn kind(&self) -> ProviderKind {
        let b = &self.base_url;
        if b.starts_with("http://localhost") || b.starts_with("http://127.") || b.starts_with("http://0.0.0.0") || b.starts_with("http://[::1]") {
            ProviderKind::Local
        } else {
            ProviderKind::Api
        }
    }

    fn list_url(&self) -> String {
        format!("{}/models", self.base_url.trim_end_matches('/'))
    }

    fn chat_url(&self) -> String {
        format!("{}/chat/completions", self.base_url.trim_end_matches('/'))
    }
}

fn message_to_openai(m: &crate::types::Message) -> Value {
    let text: String = m
        .content
        .iter()
        .filter_map(|b| match b {
            ContentBlock::Text { text } => Some(text.clone()),
            _ => None,
        })
        .collect();
    match m.role {
        Role::User => {
            // Tool results become user messages with the tool marker, plus the
            // raw results as separate tool messages below.
            let tool_results: Vec<Value> = m
                .content
                .iter()
                .filter_map(|b| match b {
                    ContentBlock::ToolResult { tool_use_id, content, is_error, .. } => Some(json!({
                        "role": "tool",
                        "tool_call_id": tool_use_id,
                        "content": content,
                        "is_error": is_error.unwrap_or(false),
                    })),
                    _ => None,
                })
                .collect();
            if tool_results.is_empty() {
                json!({ "role": "user", "content": text })
            } else {
                // A user turn that is purely tool results: emit only the tool
                // messages (OpenAI protocol requires an assistant turn with
                // tool_calls before them, which we always produce).
                if m.content.iter().all(|b| matches!(b, ContentBlock::ToolResult { .. })) {
                    Value::Array(tool_results)
                } else {
                    let mut v = vec![json!({ "role": "user", "content": text })];
                    v.extend(tool_results);
                    Value::Array(v)
                }
            }
        }
        Role::Assistant => {
            let tool_calls: Vec<Value> = m
                .content
                .iter()
                .filter_map(|b| match b {
                    ContentBlock::ToolUse { id, name, input } => Some(json!({
                        "id": id,
                        "type": "function",
                        "function": { "name": name, "arguments": serde_json::to_string(input).unwrap_or_default() }
                    })),
                    _ => None,
                })
                .collect();
            if tool_calls.is_empty() {
                json!({ "role": "assistant", "content": text })
            } else {
                let content = if text.is_empty() { Value::Null } else { json!(text) };
                json!({ "role": "assistant", "content": content, "tool_calls": tool_calls })
            }
        }
    }
}

impl Provider for OpenAiCompatibleProvider {
    fn id(&self) -> &str {
        &self.provider_id
    }
    fn api_base(&self) -> &str {
        &self.base_url
    }
    fn kind(&self) -> ProviderKind {
        self.kind()
    }

    fn list_models(&self) -> Result<Vec<ModelInfo>, String> {
        let mut req = http().get(&self.list_url());
        if let Some(key) = &self.api_key {
            req = req.set("authorization", &format!("Bearer {key}"));
        }
        let resp = req.timeout(std::time::Duration::from_secs(8)).call();
        let kind = self.kind();
        match resp {
            Ok(resp) => {
                let body: Value = resp.into_json().map_err(|e| e.to_string())?;
                let mut out = Vec::new();
                if let Some(data) = body.get("data").and_then(Value::as_array) {
                    for m in data {
                        let id = m.get("id").and_then(Value::as_str).unwrap_or_default();
                        if !id.is_empty() {
                            out.push(ModelInfo {
                                id: format!("{}/{}", self.provider_id, id),
                                provider: self.provider_id.clone(),
                                model: id.to_string(),
                                name: id.to_string(),
                                kind,
                                context: m.get("context_length").and_then(Value::as_u64),
                                default: None,
                            });
                        }
                    }
                }
                out.sort_by(|a, b| a.model.cmp(&b.model));
                if out.is_empty() {
                    out = super::catalog_models(&self.provider_id, &self.base_url, kind);
                }
                Ok(out)
            }
            Err(_) => Ok(super::catalog_models(&self.provider_id, &self.base_url, kind)),
        }
    }

    fn chat(
        &self,
        req: &ChatRequest<'_>,
        emit: &mut dyn FnMut(StreamEvent),
        cancel: &AtomicBool,
    ) -> Result<AssistantTurn, String> {
        let label = self.provider_id.as_str();

        let messages: Vec<Value> = req
            .messages
            .iter()
            .flat_map(|m| {
                let v = message_to_openai(m);
                match v {
                    Value::Array(items) => items,
                    single => vec![single],
                }
            })
            .collect();
        let tools: Vec<Value> = req.tools.iter().map(super::openai_tool).collect();

        let mut body = json!({
            "model": self.model,
            "messages": messages,
            "max_tokens": req.max_tokens,
            "stream": true,
        });
        if !tools.is_empty() {
            body["tools"] = json!(tools);
        }
        let mut body_with_usage = body.clone();
        body_with_usage["stream_options"] = json!({ "include_usage": true });

        let post = |b: &Value| -> Result<ureq::Response, ureq::Error> {
            let mut r = http().post(&self.chat_url());
            if let Some(key) = &self.api_key {
                r = r.set("authorization", &format!("Bearer {key}"));
            }
            r.set("content-type", "application/json").send_json(b.clone())
        };

        // Most servers accept stream_options; some local runtimes reject it.
        let response = match post(&body_with_usage) {
            Ok(r) => r,
            Err(e) => {
                let msg = super::http_error(label, e);
                if msg.contains("stream_options") || msg.contains("include_usage") {
                    post(&body).map_err(|e| super::http_error(label, e))?
                } else {
                    return Err(msg);
                }
            }
        };

        let reader = std::io::BufReader::new(response.into_reader());
        let mut turn = AssistantTurn::default();
        // (index, id, name, accumulated arguments JSON)
        let mut partial_tools: Vec<(usize, String, String, String)> = Vec::new();

        for item in super::SseLines::new(reader, "data:") {
            if cancel.load(Ordering::Relaxed) {
                return Err("cancelled".into());
            }
            let data = item.map_err(|e| format!("{label} stream read failed: {e}"))?;
            let v: Value = match serde_json::from_str(&data) {
                Ok(v) => v,
                Err(_) => continue,
            };
            let delta = v.pointer("/choices/0/delta").cloned().unwrap_or(Value::Null);
            if let Some(text) = delta.get("content").and_then(Value::as_str) {
                if !text.is_empty() {
                    turn.text.push_str(text);
                    emit(StreamEvent::TextDelta(text.to_string()));
                }
            }
            if let Some(calls) = delta.get("tool_calls").and_then(Value::as_array) {
                for call in calls {
                    let index = call.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                    let fnobj = call.get("function").cloned().unwrap_or(Value::Null);
                    let name = fnobj.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
                    let arg = fnobj.get("arguments").and_then(Value::as_str).unwrap_or_default().to_string();
                    match partial_tools.iter_mut().find(|(i, _, _, _)| *i == index) {
                        Some((_, _id, name_ref, args)) => {
                            if !name.is_empty() {
                                name_ref.push_str(&name);
                            }
                            args.push_str(&arg);
                        }
                        None => {
                            let id = call.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
                            partial_tools.push((index, id, name, arg));
                        }
                    }
                }
            }
            if let Some(u) = v.get("usage") {
                turn.usage.input_tokens = u.get("prompt_tokens").and_then(Value::as_u64).unwrap_or(0);
                turn.usage.output_tokens = u.get("completion_tokens").and_then(Value::as_u64).unwrap_or(0);
                emit(StreamEvent::Usage(Usage {
                    input_tokens: turn.usage.input_tokens,
                    output_tokens: turn.usage.output_tokens,
                }));
            }
        }

        for (_, id, name, args) in partial_tools {
            if name.is_empty() {
                continue;
            }
            let input: Value = serde_json::from_str(&args).unwrap_or(Value::Null);
            turn.tool_calls.push(crate::types::ToolCall { id, name, input });
        }
        Ok(turn)
    }
}
