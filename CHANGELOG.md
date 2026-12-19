# Changelog

All notable changes to Harmus are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.2.0]

### Added

**Planning and execution**
- `harmus plan <goal>` and `--plan` / `--plan-only` produce a structured,
  revisable plan without offering tools
- `update_plan` lets the model mark steps completed, pending, or failed
- Repeated identical tool calls and turn caps stop runaway loops
- Cancellation propagates to the agent loop and to running shell commands

**Verification**
- Project detection for Rust, Node/Bun, Python, Go, Make, and custom
  `verify` settings
- Automatic verification after file changes runs project checks and tests,
  plus `harmus verify`
- Structured `VerificationReport` distinguishes verified changes from
  unverified or failed ones; the CLI never reports success for failed checks

**Context**
- Automatic compaction with model-generated summaries and a deterministic
  extractive fallback
- Preserves the system prompt, task summary, and recent messages; keeps
  tool results and file paths in the summary
- Per-model context-window budgets and token estimates

**Tools**
- `apply_patch` for structured multi-file patches with atomic writes and
  Git-conflict protection
- `git` for read-only status, diff, log, branches, and show
- `diagnostics` for compiler/linter output
- `find_symbol` for definitions and references
- `test` for project test execution with structured results
- `read`, `write`, `edit`, `glob`, `grep`, and `ls` gained line numbers,
  binary detection, large-file limits, atomic writes, consistent ignore
  rules, and workspace enforcement

**Git awareness**
- Repository detection, before/after snapshots, diffs, dirty-file tracking,
  and summaries
- Refuses to overwrite files with pre-existing uncommitted changes unless
  they were read in the session or `force` is set
- Session transcripts are excluded from Git summaries

**Sessions**
- `sessions list`, `show`, `search`, `resume`, `rename`, `delete`, and
  `stats`
- Persistent task summaries, plans, usage, verification state, and change
  records in JSONL
- Session resume through the CLI and JSON-RPC

**TUI**
- Markdown rendering, code highlighting, collapsible tool output, streaming
  status, model/context/token indicators, input history, multiline input,
  and terminal resizing

**Providers**
- Exponential-backoff retries, rate-limit detection, request timeouts, and
  clearer errors
- Malformed and fenced tool arguments are repaired or reported instead of
  executed
- Provider connection testing and model capability checks
- OpenRouter-compatible streaming and usage handling

**Plugins**
- Metadata and semver validation, API-version checks, permission
  declarations, configuration, and workspace-safe path resolution
- `plugins list`, `info`, `enable`, `disable`, `validate`, and `config`
- Invalid plugins are reported and never loaded

**Security**
- Workspace-confined filesystem tools and plugin path resolution
- Configurable shell approval, destructive-command detection, and
  command timeouts
- Commit, push, merge, tag, and PR commands always require approval
- API-key redaction in logs and error paths
- Plugin permission declarations with enforced workspace path resolution

### Changed

- `harmus ask` now supports `--plan`, `--plan-only`, `--resume`,
  `--no-verify`, `--yes`, and `--max-turns`
- Session records are append-only and older transcripts remain readable
- Version bumped to 0.2.0 across Rust crates, TypeScript packages, and the
  plugin SDK

### Fixed

- Streaming interruptions and malformed tool arguments no longer corrupt a
  turn
- Verification failures are reported separately from model output
- Git summaries no longer include Harmus session files

## [0.1.0]

Initial release.

### Added

**Core engine (Rust)**
- Agent loop with tool calling
- Built-in tools: `read`, `write`, `edit`, `bash`, `glob`, `grep`, `ls`
- Session persistence as JSONL transcripts in `.harmus/sessions/`
- Markdown context loading: `harmus.md` (plus `.override` and `.local` variants), `AGENTS.md`, `SKILLS.md`, `PLUGINS.md`, `TEAM.md`, `TOOLS.md`, `REVIEW.md`, `TESTING.md`, `SECURITY.md`, `README.md`, and everything under `.harmus/context/`, `.harmus/agents/`, and `.harmus/skills/`
- Global context via `~/.harmus/harmus.md` and parent-directory context, deduplicated
- `.harmusignore` support (gitignore syntax) applied alongside `.gitignore` to `glob`, `grep`, and `ls`

**Models**
- API providers: Anthropic, OpenAI, Google Gemini, OpenRouter, Groq, DeepSeek, Mistral, xAI, Together, Fireworks
- Custom OpenAI-compatible endpoints via `providers.<name>.baseUrl`
- Local runtimes: Ollama, LM Studio, llama.cpp, auto-detected on default ports (or `OLLAMA_HOST`)
- API keys from environment variables, each with an `HARMUS_`-prefixed alias
- Model resolution order: flag, `HARMUS_MODEL`, project settings, global config, auto-detect
- Offline `mock/echo` model for testing

**Interface**
- Interactive terminal UI built on OpenTUI
- Live model switching with `harmus tui --model <id>`

**CLI (TypeScript + Bun)**
- Commands: `tui`, `ask` / `run`, `models`, `init`, `context`, `sessions`, `plugins`, `config`, `doctor`, `version`
- Project and global configuration in `.harmus/settings.json` and `~/.harmus/config.json`
- JSON-RPC protocol over stdio between the TypeScript layer and the Rust core

**Plugins**
- Plugin runtime on Bun supporting tools, commands, and hooks
- Plugin Development SDK (`@carendil-ai/harmus-plugin-sdk`) with `definePlugin` and `defineTool`
- `harmus plugins create` scaffolding
- Example plugin: `examples/plugins/word-count`

**Distribution**
- `install.sh` (Linux, macOS) and `install.ps1` (Windows) installers that set up Bun and Rust if missing
- Binaries installed to `~/.harmus/bin`: `harmus`, `harmus-core`, `harmus-tui`

**Documentation**
- README, architecture, models, context files, plugins, and CLI reference guides
- `SECURITY.md`, `CONTRIBUTING.md`, and `AGENTS.md`

[0.1.0]: https://github.com/carendil-ai/harmus/releases/tag/v0.1.0
