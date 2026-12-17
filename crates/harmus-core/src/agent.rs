//! The agent loop: model streaming, tool execution, and event emission.
//! This is the engine extracted from the upstream coding-agent, rebuilt in
//! Rust.

use crate::config::{Config, ResolvedModel};
use crate::providers::ChatRequest;
use crate::session::Session;
use crate::tools::{builtin_tools, Tool, ToolCtx, ToolResult};
use crate::types::{AssistantTurn, ContentBlock, Message, ToolCall, ToolSpec, Usage};
use serde_json::{json, Value};
use std::sync::Arc;
use std::sync::atomic::Ordering;

/// External tool definitions supplied by the host (plugins).
#[derive(Debug, Clone)]
pub struct ExternalTool {
    pub spec: ToolSpec,
}

/// Events emitted while an agent turn runs.
#[derive(Debug, Clone)]
pub enum AgentEvent {
    TurnStart { turn: u32 },
    TextDelta { text: String },
    ToolStart { name: String, input: Value },
    ToolEnd { name: String, output: String, error: bool },
    TurnEnd { turn: u32 },
    Usage { usage: Usage },
}

impl AgentEvent {
    pub fn to_json(&self) -> Value {
        match self {
            AgentEvent::TurnStart { turn } => json!({ "type": "turn_start", "turn": turn }),
            AgentEvent::TextDelta { text } => json!({ "type": "text_delta", "text": text }),
            AgentEvent::ToolStart { name, input } => json!({ "type": "tool_start", "name": name, "input": input }),
            AgentEvent::ToolEnd { name, output, error } => {
                json!({ "type": "tool_end", "name": name, "output": truncate_for_event(output), "error": error })
            }
            AgentEvent::TurnEnd { turn } => json!({ "type": "turn_end", "turn": turn }),
            AgentEvent::Usage { usage } => json!({ "type": "usage", "usage": usage }),
        }
    }
}

fn truncate_for_event(s: &str) -> String {
    crate::util::truncate_str(s, 4000)
}

/// Host callbacks wired into the agent loop.
pub struct AgentHooks {
    /// Streaming event sink.
    pub emit: Box<dyn FnMut(AgentEvent) + Send>,
    /// Execute an external (plugin) tool.
    pub external: Option<Box<dyn Fn(&ToolCall) -> ToolResult + Send>>,
    /// Approval gate for shell commands (returns true to run).
    pub approve_bash: Option<Box<dyn Fn(&str) -> bool + Send>>,
}

impl AgentHooks {
    pub fn noop() -> AgentHooks {
        AgentHooks { emit: Box::new(|_| {}), external: None, approve_bash: None }
    }
}

/// Outcome of one user request through the loop.
#[derive(Debug, Default)]
pub struct TurnOutcome {
    pub text: String,
    pub turns: u32,
    pub tool_calls: u32,
    pub usage: Usage,
}

/// Run one user request to completion (streaming events through `hooks`).
pub fn run_turn(
    session: &Arc<Session>,
    provider: &dyn crate::providers::Provider,
    config: &Config,
    external_tools: &[ExternalTool],
    user_text: &str,
    hooks: &mut AgentHooks,
) -> Result<TurnOutcome, String> {
    // Push the user message.
    session.push_message(Message::user_text(user_text));

    let builtin: Vec<Box<dyn Tool>> = builtin_tools();
    // The full tool list advertised to the model.
    let mut specs: Vec<ToolSpec> = builtin.iter().map(|t| t.spec()).collect();
    specs.extend(external_tools.iter().map(|t| t.spec.clone()));

    session.cancel.store(false, Ordering::Relaxed);
    let mut outcome = TurnOutcome::default();
    let ctx = ToolCtx {
        cwd: session.cwd.clone(),
        root: session.root.clone(),
        cancel: session.cancel.clone(),
        env: vec![
            ("HARMUS_SESSION_ID".into(), session.id.clone()),
            ("HARMUS_MODEL".into(), session.model_id()),
            ("HARMUS_CWD".into(), session.cwd.to_string_lossy().to_string()),
        ],
    };

    let mut turn: u32 = 0;
    loop {
        if session.cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        turn += 1;
        if turn > config.max_turns {
            return Err(format!("reached the maximum of {} turns for one request", config.max_turns));
        }
        (hooks.emit)(AgentEvent::TurnStart { turn });

        // Hold the history lock only for the duration of the model call.
        let reply: AssistantTurn = {
            let guard = session.lock_messages();
            let req = ChatRequest {
                messages: &guard,
                system: &session.system_prompt,
                tools: &specs,
                max_tokens: 8192,
            };
            provider.chat(
                &req,
                &mut |ev| {
                    if let crate::types::StreamEvent::TextDelta(t) = ev {
                        (hooks.emit)(AgentEvent::TextDelta { text: t });
                    }
                },
                &session.cancel,
            )?
        };

        session.add_usage(reply.usage);
        outcome.usage.add(reply.usage);
        (hooks.emit)(AgentEvent::Usage { usage: reply.usage });

        // Persist the assistant message.
        let mut blocks: Vec<ContentBlock> = Vec::new();
        if !reply.text.is_empty() {
            blocks.push(ContentBlock::text(reply.text.clone()));
        }
        for call in &reply.tool_calls {
            blocks.push(ContentBlock::ToolUse {
                id: call.id.clone(),
                name: call.name.clone(),
                input: call.input.clone(),
            });
        }
        if blocks.is_empty() {
            blocks.push(ContentBlock::text("(no output)"));
        }
        session.push_message(Message::assistant(blocks));

        outcome.text.push_str(&reply.text);
        outcome.turns += 1;

        if reply.tool_calls.is_empty() {
            (hooks.emit)(AgentEvent::TurnEnd { turn });
            return Ok(outcome);
        }

        // Execute each tool call.
        let mut results: Vec<ContentBlock> = Vec::new();
        for call in &reply.tool_calls {
            if session.cancel.load(Ordering::Relaxed) {
                return Err("cancelled".into());
            }
            (hooks.emit)(AgentEvent::ToolStart { name: call.name.clone(), input: call.input.clone() });
            outcome.tool_calls += 1;

            let result: ToolResult = if let Some(ext) = &hooks.external {
                if external_tools.iter().any(|t| t.spec.name == call.name) {
                    ext(call)
                } else {
                    exec_builtin(&builtin, call, &ctx, hooks)
                }
            } else {
                exec_builtin(&builtin, call, &ctx, hooks)
            };

            (hooks.emit)(AgentEvent::ToolEnd {
                name: call.name.clone(),
                output: result.output.clone(),
                error: result.error,
            });
            results.push(ContentBlock::ToolResult {
                tool_use_id: call.id.clone(),
                name: call.name.clone(),
                content: crate::util::truncate_str(&result.output, 100 * 1024),
                is_error: Some(result.error),
            });
        }

        session.push_message(Message::user_blocks(results));
        (hooks.emit)(AgentEvent::TurnEnd { turn });
    }
}

fn exec_builtin(
    builtin: &[Box<dyn Tool>],
    call: &ToolCall,
    ctx: &ToolCtx,
    hooks: &mut AgentHooks,
) -> ToolResult {
    let Some(tool) = builtin.iter().find(|t| t.name() == call.name) else {
        return ToolResult::err(format!(
            "unknown tool `{}` — available: {}",
            call.name,
            builtin.iter().map(|t| t.name()).collect::<Vec<_>>().join(", ")
        ));
    };
    if tool.name() == "bash" {
        if let Some(approve) = &hooks.approve_bash {
            let command = call.input.get("command").and_then(Value::as_str).unwrap_or_default();
            if !approve(command) {
                return ToolResult::err("user declined to run this command");
            }
        }
    }
    if !call.input.is_object() && !call.input.is_null() {
        return ToolResult::err(format!("{}: tool input must be a JSON object", call.name));
    }
    tool.execute(&call.input, ctx)
}

/// Convenience: build a provider for a resolved model (with mock override).
pub fn provider_for(resolved: &ResolvedModel) -> Box<dyn crate::providers::Provider> {
    if let Some(m) = crate::providers::mock::try_instantiate_mock(&format!("{}/{}", resolved.def.id, resolved.model)) {
        return m;
    }
    crate::config::instantiate(resolved)
}
