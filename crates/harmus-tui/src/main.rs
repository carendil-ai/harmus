//! harmus-tui — the Harmus interactive terminal UI, built with OpenTUI.
//!
//! A split-footer chat layout (the OpenTUI Scrollback + SplitFooter pair):
//! transcript above, prompt below, streaming agent turns from the Rust core
//! embedded as a library. Harmus is a product of Carendil.

use harmus_core::agent::{provider_for, run_turn, AgentEvent, AgentHooks};
use harmus_core::config::Config;
use harmus_core::context::load_context_files;
use harmus_core::session::Session;
use harmus_core::system::build_system_prompt;
use opentui::native::MouseTracking;
use opentui::prelude::*;
use opentui::split::{Scrollback, SnapshotOptions, SplitFooter};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

const FOOTER_HEIGHT: u16 = 6;
const TICK_FPS: f64 = 30.0;
const REPLAY_MIN_INTERVAL: Duration = Duration::from_millis(80);
const MAX_TRANSCRIPT_LINES: usize = 600;

/// Transcript line kinds, mapped to prefix and color at render time.
#[derive(Clone, Copy, PartialEq)]
enum LineKind {
    Info,
    User,
    Assistant,
    Tool,
    ToolOut,
    Error,
}

/// Shared UI state (transcript + flags), cloned per handler.
#[derive(Clone)]
struct Ui {
    transcript: Rc<RefCell<Vec<(LineKind, String)>>>,
    dirty: Rc<Cell<bool>>,
    last_replay: Rc<Cell<Instant>>,
    running: Rc<Cell<bool>>,
}

/// Messages from an agent worker thread to the UI loop.
enum UiMsg {
    Event(AgentEvent),
    Done(Result<harmus_core::agent::TurnOutcome, String>),
}

fn main() -> opentui::Result<()> {
    let mut args = std::env::args().skip(1);
    let mut model: Option<String> = None;
    let mut cwd: Option<String> = None;
    let mut initial: Option<String> = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--model" | "-m" => model = args.next(),
            "--cwd" => cwd = args.next(),
            "--help" | "-h" => {
                println!("harmus-tui [--model provider/model] [--cwd dir] [initial prompt]");
                return Ok(());
            }
            _ => initial = Some(arg),
        }
    }
    let cwd = cwd
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    let cwd = harmus_core::util::absolute(&cwd);

    let config = Config::load(&cwd);
    let resolved = match config.resolve_model(model.as_deref()) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("harmus-tui: cannot start: {e}");
            eprintln!("  pick a model:  harmus models            (then: harmus-tui --model <id>)");
            eprintln!("  or set a key:  export ANTHROPIC_API_KEY=... / OPENAI_API_KEY=... etc.");
            std::process::exit(1);
        }
    };

    let context_files = load_context_files(&cwd);
    let ignore_patterns = harmus_core::ignore::harmusignore_patterns(&config.project_root);
    let system_prompt = build_system_prompt(&cwd, &context_files, &[], &ignore_patterns);
    let session = Arc::new(Session::new(
        cwd.clone(),
        config.project_root.clone(),
        resolved.id(),
        context_files,
        system_prompt,
    ));

    let mut options = AppOptions { exit_on_ctrl_c: false, ..AppOptions::default() };
    options.host.split_footer = Some(FOOTER_HEIGHT);
    options.host.terminal.mouse = MouseTracking::Off;
    let app = App::new(options)?;
    let theme = app.theme();
    let footer = SplitFooter::of(app.session()).expect("the app runs in a split footer");
    let scrollback = Scrollback::new(&app)?;

    let status = Text::new(&app, "").fg(theme.muted);
    let prompt = Input::new(&app);
    app.root()
        .padding_x(1)
        .child(&View::new(&app).border(BorderStyle::Rounded).border_color(theme.accent).child(&prompt))
        .child(&status);

    let ui = Ui {
        transcript: Rc::new(RefCell::new(Vec::new())),
        dirty: Rc::new(Cell::new(false)),
        last_replay: Rc::new(Cell::new(Instant::now())),
        running: Rc::new(Cell::new(false)),
    };

    // Banner.
    push(&ui, LineKind::Info, format!(
        "Harmus v{} — by Carendil · model {} · {}",
        harmus_core::VERSION,
        session.model_id(),
        cwd.display()
    ));
    push(
        &ui,
        LineKind::Info,
        format!("{} markdown context file(s) loaded · /help for commands · Esc cancels a run or quits", session.context_files.len()),
    );

    let (tx, rx) = mpsc::channel::<UiMsg>();

    // Submit handler: slash commands, or an agent turn on a worker thread.
    {
        let tx = tx.clone();
        let footer = footer.clone();
        let session = session.clone();
        let config = config.clone();
        let ui = ui.clone();
        let status = status.clone();
        prompt.clone().on_submit(move |cx, value| {
            let line = value.trim().to_owned();
            if line.is_empty() {
                return;
            }
            if line.starts_with('/') {
                let (cmd, rest) = line.split_once(' ').unwrap_or((line.as_str(), ""));
                match cmd {
                    "/quit" | "/exit" => {
                        check(cx, footer.leave());
                        cx.quit();
                    }
                    "/help" => {
                        for text in [
                            "/model <id> — switch the model (e.g. ollama/llama3.3, anthropic/claude-sonnet-4-5-20250929)",
                            "/context — list loaded markdown context files",
                            "/status — session status",
                            "/clear — clear the transcript view",
                            "/quit — leave (Esc also works)",
                        ] {
                            push(&ui, LineKind::Info, text.to_string());
                        }
                        status.set_text(" help printed");
                    }
                    "/model" => {
                        if rest.trim().is_empty() {
                            push(&ui, LineKind::Info, format!("current model: {}", session.model_id()));
                        } else {
                            let want = rest.trim();
                            match config.resolve_model(Some(want)) {
                                Ok(r) => {
                                    session.set_model_id(&r.id());
                                    push(&ui, LineKind::Info, format!("model switched to {}", r.id()));
                                    status.set_text(format!(" model: {}", r.id()));
                                }
                                Err(e) => push(&ui, LineKind::Error, format!("model switch failed: {e}")),
                            }
                        }
                    }
                    "/context" => {
                        for f in session.context_files.iter() {
                            push(&ui, LineKind::Info, format!("{} [{}]", f.path.display(), f.role));
                        }
                    }
                    "/status" => {
                        let usage = session.usage.lock().unwrap();
                        push(&ui, LineKind::Info, format!(
                            "session {} · model {} · {} message(s) · {} in / {} out tokens",
                            session.id,
                            session.model_id(),
                            session.message_count(),
                            usage.input_tokens,
                            usage.output_tokens
                        ));
                    }
                    "/clear" => {
                        ui.transcript.borrow_mut().clear();
                        ui.dirty.set(true);
                    }
                    other => push(&ui, LineKind::Error, format!("unknown command {other}")),
                }
                return;
            }

            if ui.running.get() {
                push(&ui, LineKind::Error, "a turn is already running — Esc cancels it".into());
                return;
            }

            push(&ui, LineKind::User, line.clone());
            ui.running.set(true);
            status.set_text(" working… (Esc cancels)");

            let tx = tx.clone();
            let session = session.clone();
            let config = config.clone();
            let model_now = session.model_id();
            let tx2 = tx.clone();
            std::thread::spawn(move || {
                let result = match config.resolve_model(Some(&model_now)) {
                    Ok(r) => {
                        let provider = provider_for(&r);
                        let mut hooks = AgentHooks {
                            emit: Box::new(move |event: AgentEvent| {
                                let _ = tx.send(UiMsg::Event(event));
                            }),
                            external: None,
                            approve_bash: None,
                        };
                        run_turn(&session, provider.as_ref(), &config, &[], &line, &mut hooks).map_err(|e| e.to_string())
                    }
                    Err(e) => Err(e),
                };
                let _ = tx2.send(UiMsg::Done(result));
            });
        });
    }

    // Streaming: drain the worker channel and repaint (throttled replay).
    {
        let ui = ui.clone();
        let footer = footer.clone();
        let scrollback = scrollback.clone();
        let status = status.clone();
        let theme = app.theme();
        let session = session.clone();
        let _tick = app.on_animation_tick(TICK_FPS, move |_cx, _tick| {
            while let Ok(msg) = rx.try_recv() {
                match msg {
                    UiMsg::Event(AgentEvent::TurnStart { .. }) => {
                        push(&ui, LineKind::Assistant, String::new());
                    }
                    UiMsg::Event(AgentEvent::TextDelta { text }) => {
                        {
                            let mut t = ui.transcript.borrow_mut();
                            match t.last_mut() {
                                Some(last) if last.0 == LineKind::Assistant => last.1.push_str(&text),
                                _ => t.push((LineKind::Assistant, text)),
                            }
                        }
                        ui.dirty.set(true);
                    }
                    UiMsg::Event(AgentEvent::ToolStart { name, input }) => {
                        let preview = harmus_core::tools::input_preview(&name, &input);
                        push(&ui, LineKind::Tool, format!("{name} — {}", truncate_chars(&preview, 100)));
                    }
                    UiMsg::Event(AgentEvent::ToolEnd { name, output, error }) => {
                        let kind = if error { LineKind::Error } else { LineKind::ToolOut };
                        let first: String = output.lines().take(3).collect::<Vec<&str>>().join(" | ");
                        push(&ui, kind, format!("{name}: {}", truncate_chars(&first, 200)));
                    }
                    UiMsg::Event(AgentEvent::Usage { .. }) | UiMsg::Event(AgentEvent::TurnEnd { .. }) => {}
                    UiMsg::Done(Ok(outcome)) => {
                        ui.running.set(false);
                        let usage = session.usage.lock().unwrap();
                        status.set_text(format!(
                            " ready · {} turn(s), {} tool call(s) · {} in / {} out tokens",
                            outcome.turns, outcome.tool_calls, usage.input_tokens, usage.output_tokens
                        ));
                    }
                    UiMsg::Done(Err(e)) => {
                        ui.running.set(false);
                        if e != "cancelled" {
                            push(&ui, LineKind::Error, e);
                        }
                        status.set_text(" ready");
                    }
                }
            }

            if ui.dirty.get() && ui.last_replay.get().elapsed() >= REPLAY_MIN_INTERVAL {
                ui.dirty.set(false);
                ui.last_replay.set(Instant::now());
                replay(&footer, &scrollback, &ui, &theme);
            }
        });
    }

    // Quit / cancel / repaint.
    {
        let footer = footer.clone();
        let ui = ui.clone();
        let session = session.clone();
        let status = status.clone();
        app.on_key(move |cx, key| {
            if key.matches("escape") || key.matches("ctrl+c") {
                if ui.running.get() {
                    session.cancel.store(true, Ordering::Relaxed);
                    status.set_text(" cancelling…");
                } else {
                    check(cx, footer.leave());
                    cx.quit();
                }
            } else if key.matches("ctrl+l") {
                ui.dirty.set(true);
            }
        });
    }

    prompt.focus();

    // An initial prompt runs the first turn automatically.
    if let Some(text) = initial {
        push(&ui, LineKind::User, text.clone());
        ui.running.set(true);
        status.set_text(" working… (Esc cancels)");
        let tx = tx.clone();
        let session = session.clone();
        let config = config.clone();
        let model_now = session.model_id();
        let tx2 = tx.clone();
        std::thread::spawn(move || {
            let result = match config.resolve_model(Some(&model_now)) {
                Ok(r) => {
                    let provider = provider_for(&r);
                    let mut hooks = AgentHooks {
                        emit: Box::new(move |event: AgentEvent| {
                            let _ = tx.send(UiMsg::Event(event));
                        }),
                        external: None,
                        approve_bash: None,
                    };
                    run_turn(&session, provider.as_ref(), &config, &[], &text, &mut hooks).map_err(|e| e.to_string())
                }
                Err(e) => Err(e),
            };
            let _ = tx2.send(UiMsg::Done(result));
        });
    }

    app.run()
}

fn push(ui: &Ui, kind: LineKind, text: String) {
    let mut t = ui.transcript.borrow_mut();
    if t.len() >= MAX_TRANSCRIPT_LINES {
        let excess = t.len() - MAX_TRANSCRIPT_LINES + 1;
        t.drain(0..excess);
    }
    t.push((kind, text));
    drop(t);
    ui.dirty.set(true);
}

fn replay(footer: &SplitFooter, scrollback: &Scrollback, ui: &Ui, theme: &opentui::theme::Theme) {
    let _ = footer.reset_for_replay(true);
    let t = ui.transcript.borrow();
    for (kind, text) in t.iter() {
        for (i, line) in text.split('\n').enumerate() {
            let (prefix, color) = match kind {
                LineKind::Info => ("  ", theme.muted),
                LineKind::User => ("› ", theme.accent),
                LineKind::Assistant => (if i == 0 { "‹ " } else { "  " }, theme.foreground),
                LineKind::Tool => ("● ", theme.accent),
                LineKind::ToolOut => ("  ↳ ", theme.muted),
                LineKind::Error => ("✗ ", theme.error),
            };
            let row = if line.is_empty() && i == 0 && *kind == LineKind::Assistant {
                Text::new(scrollback.app(), "…".fg(theme.muted))
            } else {
                Text::new(scrollback.app(), vec![prefix.fg(color), line.into()])
            };
            match scrollback.snapshot(&row, SnapshotOptions::default()) {
                Ok(snap) => {
                    if footer.write(snap).is_err() {
                        return;
                    }
                }
                Err(_) => return,
            }
        }
    }
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let cut: String = s.chars().take(max).collect();
    format!("{cut}…")
}

/// Ends the app with a failure, as the event loop does for its own errors.
fn check(cx: &mut Cx<'_>, result: opentui::Result<()>) {
    if let Err(error) = result {
        cx.fail(error);
    }
}
