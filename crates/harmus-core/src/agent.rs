//! The agent loop: planning, model streaming, tool execution, context
//! compaction, loop guards, and self-verification.

use crate::config::{Config, ResolvedModel};
use crate::plan::{planning_prompt, planning_system, Plan};
use crate::providers::ChatRequest;
use crate::security::ApprovalRequest;
use crate::session::{FileChange, Session};
use crate::tools::{builtin_tools, Tool, ToolCtx, ToolResult};
use crate::types::{AssistantTurn, ContentBlock, Message, ToolCall, ToolSpec, Usage};
use crate::verify::VerificationReport;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Instant;

/// External tool definitions supplied by the host (plugins).
#[derive(Debug, Clone)]
pub struct ExternalTool {
    pub spec: ToolSpec,
}

/// Events emitted while an agent turn runs.
#[derive(Debug, Clone)]
pub enum AgentEvent {
    TurnStart {
        turn: u32,
    },
    TextDelta {
        text: String,
    },
    ToolStart {
        name: String,
        input: Value,
    },
    ToolEnd {
        name: String,
        output: String,
        error: bool,
        duration_ms: u64,
    },
    TurnEnd {
        turn: u32,
    },
    Usage {
        usage: Usage,
    },
    Plan {
        plan: Value,
    },
    Compaction {
        removed: usize,
        kept: usize,
        before_tokens: u64,
        after_tokens: u64,
    },
    Verification {
        ok: bool,
        skipped: bool,
        summary: String,
    },
    Notice {
        text: String,
    },
}

impl AgentEvent {
    pub fn to_json(&self) -> Value {
        match self {
            AgentEvent::TurnStart { turn } => json!({ "type": "turn_start", "turn": turn }),
            AgentEvent::TextDelta { text } => json!({ "type": "text_delta", "text": text }),
            AgentEvent::ToolStart { name, input } => {
                json!({ "type": "tool_start", "name": name, "input": input })
            }
            AgentEvent::ToolEnd {
                name,
                output,
                error,
                duration_ms,
            } => json!({
                "type": "tool_end",
                "name": name,
                "output": truncate_for_event(output),
                "error": error,
                "durationMs": duration_ms,
            }),
            AgentEvent::TurnEnd { turn } => json!({ "type": "turn_end", "turn": turn }),
            AgentEvent::Usage { usage } => json!({ "type": "usage", "usage": usage }),
            AgentEvent::Plan { plan } => json!({ "type": "plan", "plan": plan }),
            AgentEvent::Compaction {
                removed,
                kept,
                before_tokens,
                after_tokens,
            } => json!({
                "type": "compaction",
                "removed": removed,
                "kept": kept,
                "beforeTokens": before_tokens,
                "afterTokens": after_tokens,
            }),
            AgentEvent::Verification {
                ok,
                skipped,
                summary,
            } => {
                json!({ "type": "verification", "ok": ok, "skipped": skipped, "summary": summary })
            }
            AgentEvent::Notice { text } => json!({ "type": "notice", "text": text }),
        }
    }
}

fn truncate_for_event(s: &str) -> String {
    crate::util::truncate_str(s, 4000)
}

type EventSink = Box<dyn FnMut(AgentEvent) + Send>;
type ExternalToolFn = Box<dyn Fn(&ToolCall) -> ToolResult + Send>;
type ApprovalFn = Box<dyn Fn(&ApprovalRequest) -> bool + Send>;

/// Host callbacks wired into the agent loop.
pub struct AgentHooks {
    /// Streaming event sink.
    pub emit: EventSink,
    /// Execute an external (plugin) tool.
    pub external: Option<ExternalToolFn>,
    /// Approval gate for shell commands (returns true to run).
    pub approve: Option<ApprovalFn>,
}

impl AgentHooks {
    pub fn noop() -> AgentHooks {
        AgentHooks {
            emit: Box::new(|_| {}),
            external: None,
            approve: None,
        }
    }
}

/// Outcome of one user request through the loop.
#[derive(Debug, Default)]
pub struct TurnOutcome {
    pub text: String,
    pub turns: u32,
    pub tool_calls: u32,
    pub usage: Usage,
    /// `Some(true)` when verification passed, `Some(false)` when it failed,
    /// `None` when it did not run or no checks apply.
    pub verified: Option<bool>,
    pub verification: Option<VerificationReport>,
    pub changes: Vec<FileChange>,
    pub plan: Option<Plan>,
    /// Working-tree summary after the turn, when in a git repository.
    pub git: Option<String>,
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
    session.push_message(Message::user_text(user_text));
    run_loop(session, provider, config, external_tools, hooks)
}

/// Run planning mode: produce and store a structured plan without touching
/// files. No tools are offered to the model.
pub fn run_planning_turn(
    session: &Arc<Session>,
    provider: &dyn crate::providers::Provider,
    config: &Config,
    goal: &str,
    hooks: &mut AgentHooks,
) -> Result<Plan, String> {
    if goal.trim().is_empty() {
        return Err("planning: the goal must not be empty".into());
    }
    if session.cancel.load(Ordering::Relaxed) {
        return Err("cancelled".into());
    }
    let mut messages = session.messages();
    messages.push(Message::user_text(planning_prompt(goal)));
    let system = format!("{}\n\n{}", session.system_prompt, planning_system());
    let request = ChatRequest {
        messages: &messages,
        system: &system,
        tools: &[],
        max_tokens: config.max_output_tokens.max(1024),
    };
    let reply = {
        let emit = &mut *hooks;
        let mut on_delta = |event: crate::types::StreamEvent| {
            if let crate::types::StreamEvent::TextDelta(text) = event {
                (emit.emit)(AgentEvent::TextDelta { text });
            }
        };
        provider.chat(&request, &mut on_delta, &session.cancel)?
    };
    session.add_usage(reply.usage);
    (hooks.emit)(AgentEvent::Usage { usage: reply.usage });

    let plan = Plan::from_model_text(goal, &reply.text).ok_or_else(|| {
        format!(
            "could not parse a plan from the model response; expected a JSON object with a steps array. Response:\n{}",
            crate::util::truncate_str(&reply.text, 2000)
        )
    })?;
    session.set_plan(plan.clone());
    (hooks.emit)(AgentEvent::Plan {
        plan: plan.to_json(),
    });
    Ok(plan)
}

fn run_loop(
    session: &Arc<Session>,
    provider: &dyn crate::providers::Provider,
    config: &Config,
    external_tools: &[ExternalTool],
    hooks: &mut AgentHooks,
) -> Result<TurnOutcome, String> {
    let builtin: Vec<Box<dyn Tool>> = builtin_tools();
    let mut specs: Vec<ToolSpec> = builtin.iter().map(|t| t.spec()).collect();
    specs.extend(external_tools.iter().map(|t| t.spec.clone()));

    session.cancel.store(false, Ordering::Relaxed);
    let ctx = ToolCtx {
        cwd: session.cwd.clone(),
        root: session.root.clone(),
        cancel: session.cancel.clone(),
        env: vec![
            ("HARMUS_SESSION_ID".into(), session.id.clone()),
            ("HARMUS_MODEL".into(), session.model_id()),
            (
                "HARMUS_CWD".into(),
                session.cwd.to_string_lossy().to_string(),
            ),
        ],
        config: Arc::new(config.clone()),
        session: Some(Arc::clone(session)),
    };

    let changes_at_start = session.changes().len();
    let mut outcome = TurnOutcome::default();
    let mut turn: u32 = 0;
    let mut call_counts: HashMap<String, u32> = HashMap::new();
    let mut error_counts: HashMap<String, u32> = HashMap::new();
    let mut verification_rounds: u32 = 0;

    loop {
        if session.cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        turn += 1;
        if turn > config.max_turns {
            return Err(format!(
                "reached the maximum of {} turns for one request",
                config.max_turns
            ));
        }
        (hooks.emit)(AgentEvent::TurnStart { turn });

        // Compact before the request when history approaches the window.
        match crate::compact::compact(session, provider, config, &session.cancel) {
            Ok(Some(compaction)) => {
                (hooks.emit)(AgentEvent::Compaction {
                    removed: compaction.removed,
                    kept: compaction.kept,
                    before_tokens: compaction.before_tokens,
                    after_tokens: compaction.after_tokens,
                });
                (hooks.emit)(AgentEvent::Notice {
                    text: format!(
                        "compacted {} older message(s) into a summary ({} → {} tokens)",
                        compaction.removed, compaction.before_tokens, compaction.after_tokens
                    ),
                });
            }
            Ok(None) => {}
            Err(e) => {
                (hooks.emit)(AgentEvent::Notice {
                    text: format!("context compaction failed: {e}"),
                });
            }
        }

        let system = effective_system(session);
        let reply: AssistantTurn = {
            let guard = session.lock_messages();
            let req = ChatRequest {
                messages: &guard,
                system: &system,
                tools: &specs,
                max_tokens: config.max_output_tokens,
            };
            let emit = &mut *hooks;
            let mut on_delta = |event: crate::types::StreamEvent| {
                if let crate::types::StreamEvent::TextDelta(text) = event {
                    (emit.emit)(AgentEvent::TextDelta { text });
                }
            };
            provider.chat(&req, &mut on_delta, &session.cancel)?
        };

        session.add_usage(reply.usage);
        outcome.usage.add(reply.usage);
        (hooks.emit)(AgentEvent::Usage { usage: reply.usage });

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
            // Self-verification before reporting completion.
            let should_verify = config.verify.auto && verification_rounds < 2;
            if should_verify {
                if let Some(report) = verify_if_needed(session, config, changes_at_start) {
                    (hooks.emit)(AgentEvent::Verification {
                        ok: report.ok,
                        skipped: report.skipped,
                        summary: report.summary_line(),
                    });
                    verification_rounds += 1;
                    if !report.ok {
                        session.push_message(Message::user_text(format!(
                            "[harmus] Automatic verification failed. Fix these failures, then verify again. Do not claim success.\n\n{}",
                            report.render()
                        )));
                        (hooks.emit)(AgentEvent::Notice {
                            text: "verification failed — asking the model to fix it".into(),
                        });
                        (hooks.emit)(AgentEvent::TurnEnd { turn });
                        continue;
                    }
                }
            }
            (hooks.emit)(AgentEvent::TurnEnd { turn });
            finish_outcome(&mut outcome, session);
            return Ok(outcome);
        }

        let mut results: Vec<ContentBlock> = Vec::new();
        for (index, call) in reply.tool_calls.iter().enumerate() {
            if session.cancel.load(Ordering::Relaxed) {
                for remaining in &reply.tool_calls[index..] {
                    results.push(ContentBlock::ToolResult {
                        tool_use_id: remaining.id.clone(),
                        name: remaining.name.clone(),
                        content: "cancelled by user".into(),
                        is_error: Some(true),
                    });
                }
                session.push_message(Message::user_blocks(results));
                return Err("cancelled".into());
            }
            (hooks.emit)(AgentEvent::ToolStart {
                name: call.name.clone(),
                input: call.input.clone(),
            });
            outcome.tool_calls += 1;
            let started = Instant::now();

            let signature = format!("{}:{}", call.name, call.input);
            let repeats = {
                let count = call_counts.entry(signature).or_insert(0);
                *count += 1;
                *count
            };
            if repeats > config.max_repeated_calls {
                let message = format!(
                    "stopped: tool `{}` was called {} times with identical arguments. Inspect the previous result and change approach.",
                    call.name, repeats
                );
                results.push(ContentBlock::ToolResult {
                    tool_use_id: call.id.clone(),
                    name: call.name.clone(),
                    content: message.clone(),
                    is_error: Some(true),
                });
                session.push_message(Message::user_blocks(results));
                return Err(message);
            }

            let mut result = if let Some(parse_error) = &call.parse_error {
                ToolResult::err(format!(
                    "{}: the tool arguments were not valid JSON ({}). Re-issue the call with a valid JSON object.",
                    call.name, parse_error
                ))
            } else if let Some(request) = bash_approval(config, call) {
                let approved = hooks
                    .approve
                    .as_ref()
                    .map(|approve| approve(&request))
                    .unwrap_or(false);
                if approved {
                    execute_call(&builtin, external_tools, call, &ctx, hooks)
                } else {
                    ToolResult::err(format!(
                        "user declined to run this command ({}): {}",
                        request.reason.as_str(),
                        request.detail
                    ))
                }
            } else {
                execute_call(&builtin, external_tools, call, &ctx, hooks)
            };
            result.output = crate::security::redact_secrets(&result.output);

            if call.name == "update_plan" && !result.error {
                if let Some(plan) = session.plan() {
                    (hooks.emit)(AgentEvent::Plan {
                        plan: plan.to_json(),
                    });
                }
            }

            let duration_ms = started.elapsed().as_millis() as u64;
            (hooks.emit)(AgentEvent::ToolEnd {
                name: call.name.clone(),
                output: result.output.clone(),
                error: result.error,
                duration_ms,
            });

            if result.error {
                let error_key = format!(
                    "{}:{}",
                    call.name,
                    crate::util::truncate_str(&result.output, 300)
                );
                let count = {
                    let count = error_counts.entry(error_key).or_insert(0);
                    *count += 1;
                    *count
                };
                if count > config.max_repeated_calls {
                    results.push(ContentBlock::ToolResult {
                        tool_use_id: call.id.clone(),
                        name: call.name.clone(),
                        content: crate::util::truncate_str(&result.output, 100 * 1024),
                        is_error: Some(true),
                    });
                    session.push_message(Message::user_blocks(results));
                    return Err(format!(
                        "stopped: `{}` failed with the same error {} times; inspect the failure and try a different approach",
                        call.name, count
                    ));
                }
            }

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

fn bash_approval(config: &Config, call: &ToolCall) -> Option<ApprovalRequest> {
    if call.name != "bash" {
        return None;
    }
    let command = call
        .input
        .get("command")
        .and_then(Value::as_str)
        .unwrap_or_default();
    crate::security::bash_approval(config, command)
}

fn execute_call(
    builtin: &[Box<dyn Tool>],
    external_tools: &[ExternalTool],
    call: &ToolCall,
    ctx: &ToolCtx,
    hooks: &AgentHooks,
) -> ToolResult {
    if let Some(external) = &hooks.external {
        if external_tools.iter().any(|t| t.spec.name == call.name) {
            return external(call);
        }
    }
    let Some(tool) = builtin.iter().find(|t| t.name() == call.name) else {
        return ToolResult::err(format!(
            "unknown tool `{}` — available: {}",
            call.name,
            builtin
                .iter()
                .map(|t| t.name())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    };
    if !call.input.is_object() && !call.input.is_null() {
        return ToolResult::err(format!("{}: tool input must be a JSON object", call.name));
    }
    tool.execute(&call.input, ctx)
}

/// The system prompt for a request: the session prompt plus the persistent
/// task summary and the current plan.
fn effective_system(session: &Session) -> String {
    let mut system = session.system_prompt.clone();
    if let Some(summary) = session.task_summary() {
        system.push_str("\n\n## Task summary\n\n");
        system.push_str(&summary);
        system.push('\n');
    }
    if let Some(plan) = session.plan() {
        system.push_str("\n\n## Current plan\n\n");
        system.push_str(&plan.render());
        system.push_str(
            "\n\nKeep this plan current with the `update_plan` tool: mark the step you are working on `in_progress`, and mark steps `completed` or `failed` as you finish them. Send the full step list each time.\n",
        );
    }
    system
}

/// Run verification when the turn changed files and the last verification
/// is older than the last change. Returns the report when a run happened.
fn verify_if_needed(
    session: &Session,
    config: &Config,
    changes_at_start: usize,
) -> Option<VerificationReport> {
    let changes = session.changes();
    if changes.len() <= changes_at_start {
        return None;
    }
    let last_change = changes.last().map(|c| c.at.clone()).unwrap_or_default();
    if let Some(report) = session.verification() {
        if report.at >= last_change {
            return None;
        }
    }
    let profile = crate::verify::detect(&session.root, &config.verify);
    if profile.verify_commands.is_empty() && profile.test_commands.is_empty() {
        return None;
    }
    let report = crate::verify::run_verification(
        &profile,
        &session.cwd,
        &session.cancel,
        std::time::Duration::from_secs(config.verify.timeout_secs.clamp(10, 86_400)),
    );
    session.record_verification(&report);
    Some(report)
}

fn finish_outcome(outcome: &mut TurnOutcome, session: &Session) {
    outcome.changes = session.changes();
    outcome.plan = session.plan();
    outcome.verification = session.verification();
    outcome.verified = outcome.verification.as_ref().and_then(|report| {
        if report.skipped {
            None
        } else {
            Some(report.ok)
        }
    });
    outcome.git = crate::git::summary(&session.cwd);
}

/// Convenience: build a provider for a resolved model (with mock override).
pub fn provider_for(resolved: &ResolvedModel) -> Box<dyn crate::providers::Provider> {
    if let Some(m) = crate::providers::mock::try_instantiate_mock(&format!(
        "{}/{}",
        resolved.def.id, resolved.model
    )) {
        return m;
    }
    crate::config::instantiate(resolved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::Provider;
    use crate::types::{ModelInfo, StreamEvent};
    use std::sync::atomic::AtomicBool;
    use std::sync::Mutex;

    /// A deterministic provider that replays scripted turns.
    struct ScriptedProvider {
        turns: Mutex<Vec<AssistantTurn>>,
    }

    impl ScriptedProvider {
        fn new(turns: Vec<AssistantTurn>) -> ScriptedProvider {
            ScriptedProvider {
                turns: Mutex::new(turns),
            }
        }
    }

    impl Provider for ScriptedProvider {
        fn id(&self) -> &str {
            "scripted"
        }
        fn api_base(&self) -> &str {
            "mock://scripted"
        }
        fn list_models(&self) -> Result<Vec<ModelInfo>, String> {
            Ok(vec![])
        }
        fn chat(
            &self,
            _req: &ChatRequest<'_>,
            emit: &mut dyn FnMut(StreamEvent),
            _cancel: &AtomicBool,
        ) -> Result<AssistantTurn, String> {
            let mut turns = self.turns.lock().unwrap();
            if turns.is_empty() {
                return Ok(AssistantTurn {
                    text: "done".into(),
                    tool_calls: vec![],
                    usage: Usage {
                        input_tokens: 1,
                        output_tokens: 1,
                    },
                });
            }
            let turn = turns.remove(0);
            if !turn.text.is_empty() {
                emit(StreamEvent::TextDelta(turn.text.clone()));
            }
            Ok(turn)
        }
    }

    fn session() -> (std::path::PathBuf, Arc<Session>) {
        let dir = std::env::temp_dir().join(format!("harmus-agent-{}", crate::util::short_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let session = Arc::new(Session::new(
            dir.clone(),
            dir.clone(),
            "scripted/test".into(),
            vec![],
            "system".into(),
        ));
        (dir, session)
    }

    fn text_turn(text: &str) -> AssistantTurn {
        AssistantTurn {
            text: text.into(),
            tool_calls: vec![],
            usage: Usage {
                input_tokens: 1,
                output_tokens: 1,
            },
        }
    }

    fn tool_turn(name: &str, input: Value) -> AssistantTurn {
        AssistantTurn {
            text: String::new(),
            tool_calls: vec![ToolCall::new("c1", name, input)],
            usage: Usage {
                input_tokens: 1,
                output_tokens: 1,
            },
        }
    }

    #[test]
    fn executes_tools_and_finishes() {
        let (dir, session) = session();
        std::fs::write(dir.join("a.txt"), "hello").unwrap();
        let provider = ScriptedProvider::new(vec![
            tool_turn("read", json!({"path": "a.txt"})),
            text_turn("read it"),
        ]);
        let mut config = Config::default();
        config.verify.auto = false;
        let outcome = run_turn(
            &session,
            &provider,
            &config,
            &[],
            "read a.txt",
            &mut AgentHooks::noop(),
        )
        .unwrap();
        assert_eq!(outcome.tool_calls, 1);
        assert_eq!(outcome.turns, 2);
        assert!(outcome.text.contains("read it"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn stops_repeated_identical_calls() {
        let (dir, session) = session();
        let provider = ScriptedProvider::new(vec![
            tool_turn("ls", json!({})),
            tool_turn("ls", json!({})),
            tool_turn("ls", json!({})),
            tool_turn("ls", json!({})),
        ]);
        let config = Config {
            max_repeated_calls: 2,
            verify: crate::config::VerifySettings {
                auto: false,
                ..Default::default()
            },
            ..Default::default()
        };
        let err = run_turn(
            &session,
            &provider,
            &config,
            &[],
            "loop",
            &mut AgentHooks::noop(),
        )
        .unwrap_err();
        assert!(err.contains("identical arguments"), "{err}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn malformed_tool_arguments_are_reported_not_executed() {
        let (dir, session) = session();
        let mut call = ToolCall::new("c1", "write", json!({}));
        call.parse_error = Some("not JSON".into());
        let provider = ScriptedProvider::new(vec![
            AssistantTurn {
                text: String::new(),
                tool_calls: vec![call],
                usage: Usage::default(),
            },
            text_turn("fixed"),
        ]);
        let mut config = Config::default();
        config.verify.auto = false;
        let outcome = run_turn(
            &session,
            &provider,
            &config,
            &[],
            "write",
            &mut AgentHooks::noop(),
        )
        .unwrap();
        let history = session.messages();
        let tool_result = history
            .iter()
            .flat_map(|m| m.content.iter())
            .find_map(|b| match b {
                ContentBlock::ToolResult {
                    content, is_error, ..
                } => Some((content.clone(), *is_error)),
                _ => None,
            })
            .unwrap();
        assert_eq!(tool_result.1, Some(true));
        assert!(tool_result.0.contains("not valid JSON"));
        assert!(!dir.join("anything").exists());
        assert_eq!(outcome.turns, 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn auto_verification_marks_failed_changes_as_unverified() {
        let (dir, session) = session();
        let provider = ScriptedProvider::new(vec![
            tool_turn(
                "write",
                json!({"path": "a.txt", "content": "hello", "force": true}),
            ),
            text_turn("done"),
            text_turn("still done"),
        ]);
        let config = Config {
            verify: crate::config::VerifySettings {
                auto: true,
                commands: vec!["false".into()],
                ..Default::default()
            },
            ..Default::default()
        };
        let outcome = run_turn(
            &session,
            &provider,
            &config,
            &[],
            "write",
            &mut AgentHooks::noop(),
        )
        .unwrap();
        assert_eq!(outcome.verified, Some(false));
        let report = session.verification().unwrap();
        assert!(!report.ok);
        assert!(dir.join("a.txt").is_file());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn auto_verification_passes_when_checks_pass() {
        let (dir, session) = session();
        let provider = ScriptedProvider::new(vec![
            tool_turn(
                "write",
                json!({"path": "a.txt", "content": "hello", "force": true}),
            ),
            text_turn("done"),
        ]);
        let config = Config {
            verify: crate::config::VerifySettings {
                auto: true,
                commands: vec!["true".into()],
                ..Default::default()
            },
            ..Default::default()
        };
        let outcome = run_turn(
            &session,
            &provider,
            &config,
            &[],
            "write",
            &mut AgentHooks::noop(),
        )
        .unwrap();
        assert_eq!(outcome.verified, Some(true));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn approvals_deny_destructive_commands() {
        let (dir, session) = session();
        std::fs::write(dir.join("keep.txt"), "keep").unwrap();
        let provider = ScriptedProvider::new(vec![
            tool_turn("bash", json!({"command": "rm -rf keep.txt"})),
            text_turn("declined"),
        ]);
        let mut config = Config::default();
        config.verify.auto = false;
        let mut hooks = AgentHooks::noop();
        hooks.approve = Some(Box::new(|_| false));
        run_turn(&session, &provider, &config, &[], "delete", &mut hooks).unwrap();
        assert!(dir.join("keep.txt").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn cancellation_persists_tool_results() {
        let (dir, session) = session();
        let flag = session.cancel.clone();
        let mut hooks = AgentHooks::noop();
        hooks.emit = Box::new(move |event| {
            if let AgentEvent::ToolStart { .. } = event {
                flag.store(true, Ordering::Relaxed);
            }
        });
        let provider = ScriptedProvider::new(vec![tool_turn("ls", json!({}))]);
        let mut config = Config::default();
        config.verify.auto = false;
        let err = run_turn(&session, &provider, &config, &[], "cancel", &mut hooks).unwrap_err();
        assert_eq!(err, "cancelled");
        let history = session.messages();
        let has_result = history
            .iter()
            .flat_map(|m| m.content.iter())
            .any(|b| matches!(b, ContentBlock::ToolResult { .. }));
        assert!(
            has_result,
            "cancelled turn must leave a tool result for every tool call"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn planning_mode_sets_a_plan_without_tools() {
        let (dir, session) = session();
        let provider = ScriptedProvider::new(vec![text_turn(
            "{\"steps\": [{\"title\": \"read\"}, {\"title\": \"edit\"}]}",
        )]);
        let plan = run_planning_turn(
            &session,
            &provider,
            &Config::default(),
            "do work",
            &mut AgentHooks::noop(),
        )
        .unwrap();
        assert_eq!(plan.steps.len(), 2);
        assert!(session.plan().is_some());
        assert_eq!(session.message_count(), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn effective_system_includes_plan() {
        let (dir, session) = session();
        session.set_plan(Plan::new(
            "goal",
            vec![crate::plan::PlanStep {
                title: "step".into(),
                status: crate::plan::StepStatus::InProgress,
                note: String::new(),
            }],
        ));
        let system = effective_system(&session);
        assert!(system.contains("Current plan"));
        assert!(system.contains("update_plan"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
