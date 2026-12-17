//! `harmus-core` binary: one-shot CLI (`ask`, `models`, `tools`, `context`,
//! `sessions`, `doctor`) and the stdio JSON-RPC server used by the
//! TypeScript host (`rpc`).

use harmus_core::agent::{provider_for, run_turn, AgentEvent, AgentHooks};
use harmus_core::config::{instantiate, Config};
use harmus_core::context::{load_context_files, render_context};
use harmus_core::system::build_system_prompt;
use harmus_core::types::StreamEvent;
use harmus_core::util::format_size;
use serde_json::json;
use std::io::Write;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = run(args);
    std::process::exit(code);
}

fn run(args: Vec<String>) -> i32 {
    match args.first().map(String::as_str) {
        None | Some("help") | Some("--help") | Some("-h") => {
            print_help();
            0
        }
        Some("version") | Some("--version") | Some("-V") => {
            println!("harmus-core {} — {} v{} by {}", env!("CARGO_PKG_VERSION"), harmus_core::PRODUCT, harmus_core::VERSION, harmus_core::VENDOR);
            0
        }
        Some("rpc") => harmus_core::rpc::serve(),
        Some("ask") => cmd_ask(&args[1..]),
        Some("models") => cmd_models(&args[1..]),
        Some("tools") => cmd_tools(),
        Some("context") => cmd_context(&args[1..]),
        Some("sessions") => cmd_sessions(&args[1..]),
        Some("doctor") => cmd_doctor(&args[1..]),
        Some(other) => {
            eprintln!("harmus-core: unknown command `{other}`");
            print_help();
            2
        }
    }
}

fn print_help() {
    println!(
        "harmus-core — the Harmus agent core (built by Carendil)

USAGE:
  harmus-core rpc                                  run the stdio JSON-RPC server (used by the harmus CLI)
  harmus-core ask <prompt> [options]               one-shot agent request
  harmus-core models [--provider <id>]            list models (API + local)
  harmus-core tools                                list built-in tools
  harmus-core context [--cwd <dir>]               list loaded markdown context files
  harmus-core sessions [--cwd <dir>]              list saved sessions
  harmus-core doctor                               environment and self-test report
  harmus-core version                              print the version

OPTIONS for ask:
  --model <provider/model>   model to use (default: resolved from config/env)
  --cwd <dir>                working directory
  --json                     emit JSONL events instead of human output
  --max-turns <n>            cap the agent loop turns (default 48)"
    );
}

fn flag_value(args: &[String], name: &str) -> Option<String> {
    let mut i = 0;
    while i + 1 < args.len() {
        if args[i] == name {
            return Some(args[i + 1].clone());
        }
        i += 1;
    }
    None
}

fn has_flag(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

fn cwd_arg(args: &[String]) -> std::path::PathBuf {
    flag_value(args, "--cwd")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| std::path::PathBuf::from("."))
}

fn cmd_ask(args: &[String]) -> i32 {
    let positional: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    let Some(prompt) = positional.first().map(|s| s.to_string()) else {
        eprintln!("harmus-core ask: missing prompt");
        return 2;
    };
    let json_mode = has_flag(args, "--json");
    let cwd = harmus_core::util::absolute(&cwd_arg(args));
    let config = Config::load(&cwd);
    let model = flag_value(args, "--model").or_else(|| config.model.clone());
    let resolved = match config.resolve_model(model.as_deref()) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("harmus-core: {e}");
            eprintln!("  fix: `harmus models` to pick a model, or export an API key");
            return 1;
        }
    };
    let provider = provider_for(&resolved);

    let context_files = load_context_files(&cwd);
    let ignore_patterns = harmus_core::ignore::harmusignore_patterns(&config.project_root);
    let system_prompt = build_system_prompt(&cwd, &context_files, &[], &ignore_patterns);

    let session = std::sync::Arc::new(harmus_core::session::Session::new(
        cwd.clone(),
        config.project_root.clone(),
        resolved.id(),
        context_files,
        system_prompt,
    ));

    let mut config = config;
    if let Some(n) = flag_value(args, "--max-turns").and_then(|v| v.parse::<u32>().ok()) {
        config.max_turns = n;
    }

    if !json_mode {
        eprintln!("# Harmus ({}) — {}, cwd {}", resolved.id(), harmus_core::VENDOR, cwd.display());
    }

    let mut hooks = AgentHooks {
        emit: Box::new(move |event: AgentEvent| print_event(&event, json_mode)),
        external: None,
        approve_bash: None,
    };

    match run_turn(&session, provider.as_ref(), &config, &[], &prompt, &mut hooks) {
        Ok(outcome) => {
            if !json_mode {
                eprintln!(
                    "\n# done: {} turn(s), {} tool call(s), {} in / {} out tokens",
                    outcome.turns, outcome.tool_calls, outcome.usage.input_tokens, outcome.usage.output_tokens
                );
                eprintln!("# session: {}", session.path.display());
            } else {
                println!(
                    "{}",
                    json!({ "type": "done", "turns": outcome.turns, "toolCalls": outcome.tool_calls, "usage": outcome.usage, "session": session.path.to_string_lossy() })
                );
            }
            0
        }
        Err(e) => {
            if e == "cancelled" {
                return 130;
            }
            if json_mode {
                println!("{}", json!({ "type": "error", "message": e }));
            } else {
                eprintln!("# error: {e}");
            }
            1
        }
    }
}

fn print_event(event: &AgentEvent, json_mode: bool) {
    if json_mode {
        println!("{}", event.to_json());
        return;
    }
    match event {
        AgentEvent::TextDelta { text } => {
            let mut out = std::io::stdout();
            let _ = out.write_all(text.as_bytes());
            let _ = out.flush();
        }
        AgentEvent::ToolStart { name, input } => {
            let preview = harmus_core::tools::input_preview(name, input);
            let preview = preview.chars().take(90).collect::<String>();
            eprintln!("\n● {name} — {preview}");
        }
        AgentEvent::ToolEnd { name, output, error } => {
            let clipped = output.lines().take(4).collect::<Vec<&str>>().join("\n");
            if *error {
                eprintln!("  ↳ {name} error: {}", harmus_core::util::truncate_str(&clipped, 600));
            } else {
                eprintln!("  ↳ {name}: {}", harmus_core::util::truncate_str(&clipped, 600));
            }
        }
        AgentEvent::Usage { usage } => {
            let _ = usage;
        }
        AgentEvent::TurnStart { turn } | AgentEvent::TurnEnd { turn } => {
            let _ = turn;
        }
    }
}

fn cmd_models(args: &[String]) -> i32 {
    let cwd = harmus_core::util::absolute(&cwd_arg(args));
    let config = Config::load(&cwd);
    let provider_filter = flag_value(args, "--provider");
    let mut rows: Vec<(String, String, String)> = Vec::new();
    for def in config.provider_defs() {
        if let Some(p) = &provider_filter {
            if *p != def.id {
                continue;
            }
        }
        let resolved = harmus_core::config::ResolvedModel { def: def.clone(), model: String::new() };
        let provider = instantiate(&resolved);
        let models = provider.list_models().unwrap_or_default();
        let reachable = models.len();
        for m in models.iter().take(100) {
            rows.push((m.id.clone(), format!("{:?}", m.kind), m.context.map(|c| format!("{:>8}", format_size(c))).unwrap_or_default()));
        }
        if reachable == 0 {
            rows.push((format!("{}/—", def.id), "offline".into(), String::new()));
        }
    }
    if let Some(mock) = harmus_core::providers::mock::try_instantiate_mock("mock/echo") {
        if let Ok(models) = mock.list_models() {
            for m in models {
                rows.push((m.id, "local".into(), String::new()));
            }
        }
    }
    println!("{:<46} {:<7} {}", "MODEL", "KIND", "CONTEXT");
    for (id, kind, ctx) in rows {
        println!("{:<46} {:<7} {ctx}", id, kind);
    }
    0
}

fn cmd_tools() -> i32 {
    println!("{:<8} {}", "TOOL", "DESCRIPTION");
    for t in harmus_core::tools::builtin_tools() {
        let desc: String = t.description().chars().take(120).collect();
        println!("{:<8} {desc}", t.name());
    }
    0
}

fn cmd_context(args: &[String]) -> i32 {
    let cwd = harmus_core::util::absolute(&cwd_arg(args));
    let files = load_context_files(&cwd);
    if files.is_empty() {
        println!("(no markdown context files found)");
        println!("  create harmus.md — or run `harmus init` from the TypeScript CLI");
        return 0;
    }
    println!("MARKDOWN CONTEXT FILES for {}", cwd.display());
    for f in files.iter() {
        println!("  [{:>7}] {} ({} bytes)", f.role, f.path.display(), f.content.len());
    }
    if has_flag(args, "--render") {
        println!("\n--- rendered ---\n{}", render_context(&files));
    }
    0
}

fn cmd_sessions(args: &[String]) -> i32 {
    let cwd = harmus_core::util::absolute(&cwd_arg(args));
    let config = Config::load(&cwd);
    let sessions = harmus_core::session::list_sessions(&config.project_root);
    if sessions.is_empty() {
        println!("(no saved sessions in {})", config.project_root.join(".harmus/sessions").display());
        return 0;
    }
    println!("{:<26} {:<28} {:>7} {}", "ID", "MODEL", "MSGS", "PREVIEW");
    for s in sessions.iter().take(50) {
        println!("{:<26} {:<28} {:>7} {}", s.id, s.model, s.message_count, s.preview);
    }
    0
}

fn cmd_doctor(args: &[String]) -> i32 {
    let cwd = harmus_core::util::absolute(&cwd_arg(args));
    let config = Config::load(&cwd);
    let mut failures = 0;

    println!("Harmus doctor — core {}", harmus_core::VERSION);
    println!("  product    : {} by {}", harmus_core::PRODUCT, harmus_core::VENDOR);
    println!("  core       : OK (rust, this binary)");
    println!("  cwd        : {}", cwd.display());
    println!("  project    : {}", config.project_root.display());
    println!("  global dir : {}", harmus_core::util::global_agent_dir().display());

    // Config / model resolution.
    match config.resolve_model(None) {
        Ok(r) => println!("  model      : {} ({:?})", r.id(), r.kind()),
        Err(e) => {
            println!("  model      : NOT RESOLVED — {e}");
            failures += 1;
        }
    }

    // Context files.
    let files = load_context_files(&cwd);
    println!("  context    : {} markdown file(s)", files.len());
    for f in files.iter().take(10) {
        println!("    - {} [{}]", f.path.display(), f.role);
    }

    // Local runtimes.
    for id in ["ollama", "local"] {
        if let Some(def) = config.provider_def(id) {
            let up = harmus_core::providers::probe_local(&def.base_url);
            println!("  {id:<10}: {}", if up { "reachable" } else { "not reachable" });
        }
    }

    // Offline agent-loop self-test with the mock provider.
    let mock = harmus_core::providers::mock::try_instantiate_mock("mock/tools").unwrap();
    let session = std::sync::Arc::new(harmus_core::session::Session::new(
        cwd.clone(),
        config.project_root.clone(),
        "mock/tools".into(),
        files,
        "self-test".into(),
    ));
    let mut hooks = AgentHooks::noop();
    let req = harmus_core::providers::ChatRequest {
        messages: &[harmus_core::types::Message::user_text("self test")],
        system: "self test",
        tools: &[],
        max_tokens: 64,
    };
    let mut emit = |_e: StreamEvent| {};
    let stream_ok = mock.chat(&req, &mut emit, &session.cancel).is_ok();
    println!("  agent loop : {}", if stream_ok { "OK (mock stream)" } else { "FAIL" });
    if !stream_ok {
        failures += 1;
    }

    let outcome = run_turn(
        &session,
        mock.as_ref(),
        &config,
        &[],
        "self test: echo hi and finish",
        &mut hooks,
    );
    match outcome {
        Ok(o) => {
            let ok = o.tool_calls >= 1 && o.turns >= 2;
            println!("  tool loop  : {} ({} turns, {} tool calls)", if ok { "OK" } else { "FAIL" }, o.turns, o.tool_calls);
            if !ok {
                failures += 1;
            }
        }
        Err(e) => {
            println!("  tool loop  : FAIL — {e}");
            failures += 1;
        }
    }

    if failures > 0 {
        println!("\n{failures} check(s) failed");
        1
    } else {
        println!("\nall checks passed");
        0
    }
}
