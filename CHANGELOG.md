# Changelog

All notable changes to Harmus are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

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
