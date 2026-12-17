//! JSON-RPC 2.0 server over stdio (one JSON object per line).
//!
//! The TypeScript host (the `harmus` CLI, built on Bun) drives the core
//! through this protocol: it creates sessions, streams events, cancels
//! turns, and answers external (plugin) tool calls back into the loop.

use crate::agent::{run_turn, AgentEvent, AgentHooks, ExternalTool};
use crate::config::{instantiate, Config};
use crate::context::load_context_files;
use crate::session::{self, Session};
use crate::system::build_system_prompt;
use crate::tools::ToolResult;
use crate::types::{ToolCall, ToolSpec};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::Duration;

const EXTERNAL_TOOL_TIMEOUT: Duration = Duration::from_secs(300);

pub struct RpcState {
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    /// Pending core→client requests (external tool calls).
    pending: Mutex<HashMap<u64, mpsc::Sender<Value>>>,
    out: Arc<Mutex<std::io::Stdout>>,
    next_id: AtomicU64,
    shutdown: Arc<AtomicBool>,
    threads: Mutex<Vec<std::thread::JoinHandle<()>>>,
}

impl RpcState {
    fn write(&self, v: &Value) {
        let mut out = self.out.lock().unwrap();
        let _ = writeln!(out, "{v}");
        let _ = out.flush();
    }

    fn notify_event(&self, session_id: &str, event: AgentEvent) {
        self.write(&json!({
            "jsonrpc": "2.0",
            "method": "harmus/event",
            "params": { "sessionId": session_id, "event": event.to_json() }
        }));
    }
}

/// Side table of external tool definitions per session.
fn external_specs() -> &'static Mutex<HashMap<String, Vec<ExternalTool>>> {
    static SPECS: OnceLock<Mutex<HashMap<String, Vec<ExternalTool>>>> = OnceLock::new();
    SPECS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Run the stdio JSON-RPC server. Returns process exit code.
pub fn serve() -> i32 {
    let state = Arc::new(RpcState {
        sessions: Mutex::new(HashMap::new()),
        pending: Mutex::new(HashMap::new()),
        out: Arc::new(Mutex::new(std::io::stdout())),
        next_id: AtomicU64::new(1),
        shutdown: Arc::new(AtomicBool::new(false)),
        threads: Mutex::new(Vec::new()),
    });

    let stdin = std::io::stdin();
    let mut line = String::new();
    loop {
        line.clear();
        match stdin.lock().read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let msg: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(_) => {
                state.write(&json!({
                    "jsonrpc": "2.0", "id": Value::Null,
                    "error": { "code": -32700, "message": "parse error" }
                }));
                continue;
            }
        };

        // Response to a core→client request (id, no method).
        if msg.get("method").is_none() && msg.get("id").map(|i| !i.is_null()).unwrap_or(false) {
            if let Some(id) = msg.get("id").and_then(Value::as_u64) {
                if let Some(tx) = state.pending.lock().unwrap().remove(&id) {
                    let _ = tx.send(msg);
                }
            }
            continue;
        }

        // Notification (method, no id): ignored.
        if msg.get("id").map(Value::is_null).unwrap_or(true) && msg.get("method").is_some() {
            continue;
        }

        // A client→core request.
        let id = msg.get("id").cloned().unwrap_or(Value::Null);
        let method = msg.get("method").and_then(Value::as_str).unwrap_or_default().to_string();
        let params = msg.get("params").cloned().unwrap_or(json!({}));
        let state2 = Arc::clone(&state);

        let handle = std::thread::spawn(move || {
            let result = handle_request(&state2, &method, &params);
            let response = match result {
                Ok(v) => json!({ "jsonrpc": "2.0", "id": id, "result": v }),
                Err(msg) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32000, "message": msg } }),
            };
            state2.write(&response);
        });
        {
            let mut ts = state.threads.lock().unwrap();
            ts.retain(|t| !t.is_finished());
            ts.push(handle);
        }

        if state.shutdown.load(Ordering::Relaxed) {
            break;
        }
    }
    // Let in-flight workers flush their responses.
    let workers: Vec<_> = state.threads.lock().unwrap().drain(..).collect();
    for w in workers {
        let _ = w.join();
    }
    0
}

fn param_str<'a>(params: &'a Value, key: &str) -> Option<&'a str> {
    params.get(key).and_then(Value::as_str)
}

fn cwd_of(params: &Value) -> std::path::PathBuf {
    let cwd = param_str(params, "cwd")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    crate::util::absolute(&cwd)
}

fn handle_request(state: &Arc<RpcState>, method: &str, params: &Value) -> Result<Value, String> {
    match method {
        "initialize" => {
            let cwd = cwd_of(params);
            let config = Config::load(&cwd);
            let model = config
                .resolve_model(None)
                .map(|m| m.id())
                .unwrap_or_else(|e| format!("unresolved: {e}"));
            Ok(json!({
                "protocol": 1,
                "version": crate::VERSION,
                "product": crate::PRODUCT,
                "vendor": crate::VENDOR,
                "agentDir": crate::AGENT_DIR,
                "globalDir": crate::util::global_agent_dir().to_string_lossy(),
                "model": model,
            }))
        }
        "ping" => Ok(json!("pong")),
        "shutdown" => {
            state.shutdown.store(true, Ordering::Relaxed);
            Ok(json!("bye"))
        }
        "models.list" => {
            let cwd = cwd_of(params);
            let config = Config::load(&cwd);
            let mut all: Vec<crate::types::ModelInfo> = Vec::new();
            for def in config.provider_defs() {
                if let Some(p) = param_str(params, "provider") {
                    if p != def.id {
                        continue;
                    }
                }
                let resolved = crate::config::ResolvedModel { def: def.clone(), model: String::new() };
                let provider = instantiate(&resolved);
                if let Ok(models) = provider.list_models() {
                    all.extend(models.into_iter().filter(|m| !m.model.is_empty()).take(200));
                }
            }
            if let Some(mock) = crate::providers::mock::try_instantiate_mock("mock/echo") {
                if let Ok(models) = mock.list_models() {
                    all.extend(models);
                }
            }
            if let Some(query) = param_str(params, "query") {
                let q = query.to_lowercase();
                all.retain(|m| m.id.to_lowercase().contains(&q) || m.name.to_lowercase().contains(&q));
            }
            all.sort_by(|a, b| (a.provider.clone(), a.model.clone()).cmp(&(b.provider.clone(), b.model.clone())));
            Ok(json!({ "models": all }))
        }
        "model.resolve" => {
            let cwd = cwd_of(params);
            let config = Config::load(&cwd);
            let resolved = config.resolve_model(param_str(params, "model"))?;
            Ok(json!({
                "id": resolved.id(),
                "provider": resolved.def.id,
                "model": resolved.model,
                "kind": resolved.kind(),
                "baseUrl": resolved.def.base_url,
            }))
        }
        "tools.list" => {
            let tools: Vec<Value> = crate::tools::builtin_tools()
                .iter()
                .map(|t| t.spec())
                .map(|s| json!({ "name": s.name, "description": s.description, "inputSchema": s.input_schema }))
                .collect();
            Ok(json!({ "tools": tools }))
        }
        "context.load" => {
            let cwd = cwd_of(params);
            let files = load_context_files(&cwd);
            let files: Vec<Value> = files
                .iter()
                .map(|f| json!({ "path": f.path.to_string_lossy(), "role": f.role }))
                .collect();
            Ok(json!({ "files": files }))
        }
        "config.get" => {
            let cwd = cwd_of(params);
            let config = Config::load(&cwd);
            let providers: Vec<Value> = config
                .provider_defs()
                .iter()
                .map(|d| {
                    json!({
                        "id": d.id,
                        "kind": d.kind,
                        "baseUrl": d.base_url,
                        "builtin": d.builtin,
                        "hasKey": d.api_key.is_some(),
                    })
                })
                .collect();
            Ok(json!({
                "model": config.model,
                "defaultProvider": config.default_provider,
                "confirmBash": config.confirm_bash,
                "maxTurns": config.max_turns,
                "projectRoot": config.project_root.to_string_lossy(),
                "providers": providers,
            }))
        }
        "session.create" => {
            let cwd = cwd_of(params);
            let config = Config::load(&cwd);
            let root = config.project_root.clone();
            let resolved = config.resolve_model(param_str(params, "model"))?;
            let context_files = load_context_files(&cwd);
            let ignore_patterns = crate::ignore::harmusignore_patterns(&root);

            let mut external: Vec<ExternalTool> = Vec::new();
            if let Some(tools) = params.get("tools").and_then(Value::as_array) {
                for t in tools {
                    let name = t.get("name").and_then(Value::as_str).unwrap_or_default();
                    if name.is_empty() {
                        return Err("external tool requires a name".into());
                    }
                    if crate::tools::builtin_tools().iter().any(|b| b.name() == name) {
                        return Err(format!("external tool name `{name}` collides with a built-in tool"));
                    }
                    external.push(ExternalTool {
                        spec: ToolSpec {
                            name: name.to_string(),
                            description: t.get("description").and_then(Value::as_str).unwrap_or("A plugin tool.").to_string(),
                            input_schema: t.get("inputSchema").cloned().unwrap_or_else(|| json!({ "type": "object" })),
                        },
                    });
                }
            }

            let extra_specs: Vec<ToolSpec> = external.iter().map(|t| t.spec.clone()).collect();
            let system_prompt = build_system_prompt(&cwd, &context_files, &extra_specs, &ignore_patterns);

            let session = Arc::new(Session::new(cwd, root, resolved.id(), context_files, system_prompt));
            external_specs().lock().unwrap().insert(session.id.clone(), external);

            let context_out: Vec<Value> = session
                .context_files
                .iter()
                .map(|f| json!({ "path": f.path.to_string_lossy(), "role": f.role }))
                .collect();
            state.sessions.lock().unwrap().insert(session.id.clone(), session.clone());
            Ok(json!({
                "sessionId": session.id,
                "model": session.model_id(),
                "contextFiles": context_out,
            }))
        }
        "session.send" => {
            let session_id = param_str(params, "sessionId")
                .ok_or("session.send: missing sessionId")?
                .to_string();
            let text = param_str(params, "text").ok_or("session.send: missing text")?.to_string();
            let session = state
                .sessions
                .lock()
                .unwrap()
                .get(&session_id)
                .cloned()
                .ok_or(format!("unknown session {session_id}"))?;

            let cwd = cwd_of(params);
            let config = Config::load(&cwd);
            let external = external_specs().lock().unwrap().get(&session_id).cloned().unwrap_or_default();

            // Resolve the provider for the session's model.
            let resolved = config.resolve_model(Some(&session.model_id()))?;
            let provider = crate::agent::provider_for(&resolved);

            // External tool bridge: forward plugin tool calls to the client as
            // JSON-RPC requests and await the responses.
            let external_bridge = (!external.is_empty()).then(|| {
                let state = Arc::clone(state);
                let sid = session_id.clone();
                Box::new(
                    move |call: &ToolCall| -> ToolResult {
                        let call_id = state.next_id.fetch_add(1, Ordering::Relaxed);
                        let (tx, rx) = mpsc::channel();
                        state.pending.lock().unwrap().insert(call_id, tx);
                        state.write(&json!({
                            "jsonrpc": "2.0",
                            "id": call_id,
                            "method": "harmus/externalTool",
                            "params": { "sessionId": sid, "name": call.name, "input": call.input }
                        }));
                        match rx.recv_timeout(EXTERNAL_TOOL_TIMEOUT) {
                            Ok(response) => {
                                let result = response.get("result").cloned().unwrap_or(json!({}));
                                ToolResult {
                                    output: result.get("output").and_then(Value::as_str).unwrap_or("").to_string(),
                                    error: result.get("error").and_then(Value::as_bool).unwrap_or(false),
                                }
                            }
                            Err(_) => ToolResult::err(format!(
                                "external tool `{}` timed out after {}s",
                                call.name,
                                EXTERNAL_TOOL_TIMEOUT.as_secs()
                            )),
                        }
                    },
                ) as Box<dyn Fn(&ToolCall) -> ToolResult + Send>
            });

            let notify_state = Arc::clone(state);
            let notify_sid = session_id.clone();
            let mut hooks = AgentHooks {
                emit: Box::new(move |event: AgentEvent| {
                    notify_state.notify_event(&notify_sid, event);
                }),
                external: external_bridge,
                approve_bash: None,
            };

            let outcome = run_turn(&session, provider.as_ref(), &config, &external, &text, &mut hooks)?;
            Ok(json!({
                "ok": true,
                "text": outcome.text,
                "turns": outcome.turns,
                "toolCalls": outcome.tool_calls,
                "usage": outcome.usage,
            }))
        }
        "session.cancel" => {
            let session_id = param_str(params, "sessionId").ok_or("session.cancel: missing sessionId")?;
            let session = state
                .sessions
                .lock()
                .unwrap()
                .get(session_id)
                .cloned()
                .ok_or(format!("unknown session {session_id}"))?;
            session.cancel.store(true, Ordering::Relaxed);
            Ok(json!({ "ok": true }))
        }
        "session.list" => {
            let cwd = cwd_of(params);
            let config = Config::load(&cwd);
            let sessions: Vec<Value> = session::list_sessions(&config.project_root)
                .iter()
                .map(|s| {
                    json!({
                        "id": s.id,
                        "path": s.path.to_string_lossy(),
                        "model": s.model,
                        "createdAt": s.created_at,
                        "cwd": s.cwd,
                        "messages": s.message_count,
                        "preview": s.preview,
                    })
                })
                .collect();
            Ok(json!({ "sessions": sessions }))
        }
        "session.load" => {
            let path = param_str(params, "path").ok_or("session.load: missing path")?;
            let messages = session::load_messages(std::path::Path::new(path))?;
            let out: Vec<Value> = messages
                .iter()
                .map(|m| {
                    json!({
                        "role": m.role.to_string(),
                        "content": m.content.iter().map(|b| serde_json::to_value(b).unwrap_or_default()).collect::<Vec<_>>(),
                    })
                })
                .collect();
            Ok(json!({ "messages": out }))
        }
        _ => Err(format!("unknown method `{method}`")),
    }
}
